//! Talks to the background app over its loopback API.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

use serde_json::Value;
use studio_presence::config::Paths;
use studio_presence::security;

pub struct Client {
    port: u16,
    token: String,
}

impl Client {
    /// Reads the port and token the background app published for this user.
    pub fn locate() -> Option<Client> {
        let (port, token) = security::load_ui_endpoint(&Paths::for_current_user())?;
        Some(Client { port, token })
    }

    pub fn state(&self) -> Option<Value> {
        self.request("GET", "/ui/v1/state", None)
    }

    pub fn post(&self, path: &str, body: &str) -> Option<Value> {
        self.request("POST", path, Some(body))
    }

    fn request(&self, method: &str, path: &str, body: Option<&str>) -> Option<Value> {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let mut stream = TcpStream::connect_timeout(&address, Duration::from_millis(400)).ok()?;
        stream.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
        stream.set_write_timeout(Some(Duration::from_secs(3))).ok()?;
        let body = body.unwrap_or("");
        let head = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            self.port,
            self.token,
            body.len()
        );
        stream.write_all(head.as_bytes()).ok()?;
        stream.write_all(body.as_bytes()).ok()?;
        let mut response = Vec::new();
        stream.read_to_end(&mut response).ok()?;
        let text = String::from_utf8(response).ok()?;
        let (head, body) = text.split_once("\r\n\r\n")?;
        if head.split(' ').nth(1)? != "200" {
            return None;
        }
        serde_json::from_str(body).ok()
    }
}
