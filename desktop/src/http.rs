//! A deliberately small HTTP/1.1 reader and writer for the loopback API.
//!
//! One request per connection, bounded header and body sizes, no chunked
//! bodies, no keep-alive. That is all the plugin needs, and it keeps the
//! attack surface and the binary small compared with a general HTTP server.

use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

pub const MAX_HEADER_BYTES: usize = 4 * 1024;
pub const MAX_BODY_BYTES: usize = 16 * 1024;
pub const REQUEST_DEADLINE: Duration = Duration::from_secs(4);

#[derive(Debug, Default, Clone)]
pub struct Request {
    pub method: String,
    pub path: String,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn new(method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Self {
        Self {
            method: method.to_owned(),
            path: path.to_owned(),
            headers: headers.iter().map(|(n, v)| (n.to_lowercase(), (*v).to_owned())).collect(),
            body: body.to_vec(),
        }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub body: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReadError {
    TooLarge,
    Malformed,
    Timeout,
    Closed,
}

fn find_header_end(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|w| w == b"\r\n\r\n").map(|at| at + 4)
}

pub fn read_request(stream: &mut impl Read) -> Result<Request, ReadError> {
    let started = Instant::now();
    let mut buffer: Vec<u8> = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    let header_end = loop {
        if let Some(end) = find_header_end(&buffer) {
            break end;
        }
        if buffer.len() >= MAX_HEADER_BYTES {
            return Err(ReadError::TooLarge);
        }
        if started.elapsed() > REQUEST_DEADLINE {
            return Err(ReadError::Timeout);
        }
        match stream.read(&mut chunk) {
            Ok(0) => return Err(ReadError::Closed),
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => return Err(ReadError::Timeout),
            Err(_) => return Err(ReadError::Closed),
        }
    };
    if header_end > MAX_HEADER_BYTES {
        return Err(ReadError::TooLarge);
    }
    let head = std::str::from_utf8(&buffer[..header_end - 4]).map_err(|_| ReadError::Malformed)?;
    let mut lines = head.split("\r\n");
    let mut request_line = lines.next().ok_or(ReadError::Malformed)?.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (request_line.next(), request_line.next(), request_line.next(), request_line.next())
    else {
        return Err(ReadError::Malformed);
    };
    if !version.starts_with("HTTP/1.") || !target.starts_with('/') || method.is_empty() {
        return Err(ReadError::Malformed);
    }
    let mut headers = Vec::with_capacity(8);
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(ReadError::Malformed)?;
        if name.is_empty() || name.contains(' ') || headers.len() >= 32 {
            return Err(ReadError::Malformed);
        }
        headers.push((name.to_ascii_lowercase(), value.trim().to_owned()));
    }
    let mut request =
        Request { method: method.to_owned(), path: target.split('?').next().unwrap_or(target).to_owned(), headers, body: Vec::new() };
    if request.header("transfer-encoding").is_some() {
        return Err(ReadError::Malformed);
    }
    let length = match request.header("content-length") {
        Some(value) => value.parse::<usize>().map_err(|_| ReadError::Malformed)?,
        None => 0,
    };
    if length > MAX_BODY_BYTES {
        return Err(ReadError::TooLarge);
    }
    let mut body = buffer.split_off(header_end);
    if body.len() > length {
        return Err(ReadError::Malformed);
    }
    while body.len() < length {
        if started.elapsed() > REQUEST_DEADLINE {
            return Err(ReadError::Timeout);
        }
        let want = (length - body.len()).min(chunk.len());
        match stream.read(&mut chunk[..want]) {
            Ok(0) => return Err(ReadError::Closed),
            Ok(n) => body.extend_from_slice(&chunk[..n]),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => return Err(ReadError::Timeout),
            Err(_) => return Err(ReadError::Closed),
        }
    }
    request.body = body;
    Ok(request)
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        426 => "Upgrade Required",
        429 => "Too Many Requests",
        _ => "Internal Server Error",
    }
}

/// Writes a JSON response. No CORS headers are ever sent, so browsers cannot read it.
pub fn write_response(stream: &mut impl Write, response: &Response) -> io::Result<()> {
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        response.status,
        reason(response.status),
        response.body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(response.body.as_bytes())?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(raw: &[u8]) -> Result<Request, ReadError> {
        read_request(&mut &raw[..])
    }

    #[test]
    fn parses_a_post() {
        let request = parse(b"POST /v1/pair?x=1 HTTP/1.1\r\nHost: 127.0.0.1:1\r\nContent-Length: 2\r\n\r\n{}").unwrap();
        assert_eq!((request.method.as_str(), request.path.as_str()), ("POST", "/v1/pair"));
        assert_eq!(request.header("host"), Some("127.0.0.1:1"));
        assert_eq!(request.body, b"{}");
    }

    #[test]
    fn rejects_oversized_and_malformed_requests() {
        let big = format!("POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n", MAX_BODY_BYTES + 1);
        assert_eq!(parse(big.as_bytes()).unwrap_err(), ReadError::TooLarge);
        let long = format!("GET /{} HTTP/1.1\r\n\r\n", "a".repeat(MAX_HEADER_BYTES));
        assert_eq!(parse(long.as_bytes()).unwrap_err(), ReadError::TooLarge);
        assert_eq!(parse(b"NONSENSE\r\n\r\n").unwrap_err(), ReadError::Malformed);
        assert_eq!(parse(b"GET / HTTP/1.1\r\nbad header\r\n\r\n").unwrap_err(), ReadError::Malformed);
        assert_eq!(parse(b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap_err(), ReadError::Malformed);
        assert_eq!(parse(b"POST / HTTP/1.1\r\nContent-Length: 5\r\n\r\nab").unwrap_err(), ReadError::Closed);
        assert_eq!(parse(b"GET / HT").unwrap_err(), ReadError::Closed);
    }
}
