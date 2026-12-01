//! Pairing codes, the authentication token and request rate limiting.
//!
//! Security model in one paragraph: the server only listens on loopback, the
//! plugin proves itself with a random 256-bit token it received by presenting
//! a short-lived code the user read off the companion window, and the token
//! is stored protected for the current Windows user. This stops web pages and
//! other users on the machine. It cannot stop malware already running as the
//! same user, which could read the token from Studio's plugin settings.

use std::fs;
use std::io;
use std::time::{Duration, Instant};

use crate::config::{write_atomic, Paths};
use crate::platform;

pub const PAIRING_CODE_TTL: Duration = Duration::from_secs(5 * 60);
pub const PAIRING_ATTEMPTS: u8 = 5;
const TOKEN_FILE: &str = "pairing.bin";

pub fn random_hex(bytes: usize) -> io::Result<String> {
    let mut buffer = vec![0u8; bytes];
    platform::random_bytes(&mut buffer)?;
    let mut text = String::with_capacity(bytes * 2);
    for byte in buffer {
        text.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
        text.push(char::from_digit(u32::from(byte & 15), 16).unwrap_or('0'));
    }
    Ok(text)
}

/// Six decimal digits drawn without modulo bias.
fn random_code() -> io::Result<String> {
    const LIMIT: u32 = u32::MAX - (u32::MAX % 1_000_000);
    loop {
        let mut buffer = [0u8; 4];
        platform::random_bytes(&mut buffer)?;
        let value = u32::from_le_bytes(buffer);
        if value < LIMIT {
            return Ok(format!("{:06}", value % 1_000_000));
        }
    }
}

/// Compares without an early exit so timing does not reveal a matching prefix.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[derive(Debug, PartialEq, Eq)]
pub enum PairOutcome {
    Accepted,
    Rejected,
    NotActive,
}

#[derive(Debug, Default)]
pub struct Pairing {
    active: Option<(String, Instant, u8)>,
}

impl Pairing {
    /// Starts a pairing window and returns the code to show the user.
    pub fn begin(&mut self, now: Instant) -> io::Result<String> {
        let code = random_code()?;
        self.active = Some((code.clone(), now + PAIRING_CODE_TTL, PAIRING_ATTEMPTS));
        Ok(code)
    }

    pub fn cancel(&mut self) {
        self.active = None;
    }

    pub fn current(&mut self, now: Instant) -> Option<(&str, Duration)> {
        if self.active.as_ref().is_some_and(|(_, expires, _)| now >= *expires) {
            self.active = None;
        }
        self.active.as_ref().map(|(code, expires, _)| (code.as_str(), expires.saturating_duration_since(now)))
    }

    /// Checks a submitted code. A code is single use and dies after a few wrong guesses.
    pub fn verify(&mut self, submitted: &str, now: Instant) -> PairOutcome {
        let Some((code, expires, attempts)) = self.active.as_mut() else {
            return PairOutcome::NotActive;
        };
        if now >= *expires {
            self.active = None;
            return PairOutcome::NotActive;
        }
        if constant_time_eq(code.as_bytes(), submitted.trim().as_bytes()) {
            self.active = None;
            return PairOutcome::Accepted;
        }
        *attempts -= 1;
        if *attempts == 0 {
            self.active = None;
        }
        PairOutcome::Rejected
    }
}

/// Token bucket. `allow` is O(1) and allocation free.
#[derive(Debug)]
pub struct RateLimiter {
    capacity: f32,
    per_second: f32,
    tokens: f32,
    last: Instant,
}

impl RateLimiter {
    pub fn new(capacity: u32, per_second: u32, now: Instant) -> Self {
        Self { capacity: capacity as f32, per_second: per_second as f32, tokens: capacity as f32, last: now }
    }

    pub fn allow(&mut self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.last).as_secs_f32();
        self.last = now;
        self.tokens = (self.tokens + elapsed * self.per_second).min(self.capacity);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

pub fn load_token(paths: &Paths) -> Option<String> {
    let protected = fs::read(paths.data_dir.join(TOKEN_FILE)).ok()?;
    let plain = platform::unprotect(&protected).ok()?;
    let token = String::from_utf8(plain).ok()?;
    (token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit())).then_some(token)
}

pub fn store_token(paths: &Paths, token: &str) -> io::Result<()> {
    let protected = platform::protect(token.as_bytes())?;
    write_atomic(&paths.data_dir.join(TOKEN_FILE), &protected)
}

const UI_FILE: &str = "ui.bin";

/// Stores where and how the settings window reaches this process. Protected
/// for the current Windows user like the pairing token; regenerated on every start.
pub fn store_ui_endpoint(paths: &Paths, port: u16, token: &str) -> io::Result<()> {
    let protected = platform::protect(format!("{port} {token}").as_bytes())?;
    write_atomic(&paths.data_dir.join(UI_FILE), &protected)
}

pub fn clear_ui_endpoint(paths: &Paths) {
    let _ = fs::remove_file(paths.data_dir.join(UI_FILE));
}

pub fn load_ui_endpoint(paths: &Paths) -> Option<(u16, String)> {
    let protected = fs::read(paths.data_dir.join(UI_FILE)).ok()?;
    let text = String::from_utf8(platform::unprotect(&protected).ok()?).ok()?;
    let (port, token) = text.split_once(' ')?;
    Some((port.parse().ok()?, token.to_owned()))
}

pub fn clear_token(paths: &Paths) {
    let _ = fs::remove_file(paths.data_dir.join(TOKEN_FILE));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_six_digits_and_tokens_are_hex() {
        let code = random_code().unwrap();
        assert!(code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()));
        let token = random_hex(32).unwrap();
        assert_eq!(token.len(), 64);
        assert_ne!(token, random_hex(32).unwrap());
    }

    #[test]
    fn pairing_code_is_single_use_and_expires() {
        let now = Instant::now();
        let mut pairing = Pairing::default();
        assert_eq!(pairing.verify("000000", now), PairOutcome::NotActive);
        let code = pairing.begin(now).unwrap();
        assert_eq!(pairing.verify(&code, now), PairOutcome::Accepted);
        assert_eq!(pairing.verify(&code, now), PairOutcome::NotActive);
        let code = pairing.begin(now).unwrap();
        assert_eq!(pairing.verify(&code, now + PAIRING_CODE_TTL), PairOutcome::NotActive);
    }

    #[test]
    fn pairing_locks_after_wrong_guesses() {
        let now = Instant::now();
        let mut pairing = Pairing::default();
        let code = pairing.begin(now).unwrap();
        let wrong = if code == "111111" { "222222" } else { "111111" };
        for _ in 0..PAIRING_ATTEMPTS {
            assert_eq!(pairing.verify(wrong, now), PairOutcome::Rejected);
        }
        assert_eq!(pairing.verify(&code, now), PairOutcome::NotActive);
    }

    #[test]
    fn rate_limiter_refills() {
        let now = Instant::now();
        let mut limiter = RateLimiter::new(3, 1, now);
        assert!(limiter.allow(now) && limiter.allow(now) && limiter.allow(now));
        assert!(!limiter.allow(now));
        assert!(limiter.allow(now + Duration::from_secs(1)));
    }

    #[test]
    fn constant_time_eq_matches_equality() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
    }
}
