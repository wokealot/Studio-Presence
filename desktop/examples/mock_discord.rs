//! A stand-in for the Discord client's IPC endpoint, for manual testing on
//! Windows without Discord. It accepts the handshake, acknowledges every
//! SET_ACTIVITY and prints what it received.
//!
//! Run with `cargo run --example mock_discord`, then start the companion.

#[cfg(not(windows))]
fn main() {
    eprintln!("mock_discord only runs on Windows.");
}

#[cfg(windows)]
fn main() {
    use std::io::Write;
    use std::ptr::{null, null_mut};
    use std::time::Instant;

    use serde_json::{json, Value};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{ReadFile, WriteFile, PIPE_ACCESS_DUPLEX};
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT,
    };

    // SAFETY (all blocks below): `pipe` is a valid handle for the lifetime of the loop
    // and every buffer passed is at least as long as the length given.
    fn read_exact(pipe: HANDLE, buffer: &mut [u8]) -> bool {
        let mut filled = 0;
        while filled < buffer.len() {
            let mut read = 0u32;
            let ok = unsafe { ReadFile(pipe, buffer[filled..].as_mut_ptr(), (buffer.len() - filled) as u32, &mut read, null_mut()) };
            if ok == 0 || read == 0 {
                return false;
            }
            filled += read as usize;
        }
        true
    }

    fn send(pipe: HANDLE, op: u32, payload: &Value) {
        let body = payload.to_string().into_bytes();
        let mut frame = Vec::with_capacity(8 + body.len());
        frame.extend_from_slice(&op.to_le_bytes());
        frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
        frame.extend_from_slice(&body);
        let mut written = 0u32;
        unsafe { WriteFile(pipe, frame.as_ptr(), frame.len() as u32, &mut written, null_mut()) };
    }

    let name: Vec<u16> = r"\\.\pipe\discord-ipc-0".encode_utf16().chain(std::iter::once(0)).collect();
    let started = Instant::now();
    loop {
        let pipe = unsafe {
            CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT, 1, 65536, 65536, 0, null())
        };
        if pipe == INVALID_HANDLE_VALUE {
            eprintln!("could not create the pipe (is Discord or another mock already running?)");
            return;
        }
        println!("[{:>8.3}] waiting for a client", started.elapsed().as_secs_f64());
        let _ = std::io::stdout().flush();
        unsafe { ConnectNamedPipe(pipe, null_mut()) };
        loop {
            let mut header = [0u8; 8];
            if !read_exact(pipe, &mut header) {
                break;
            }
            let op = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
            let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
            let mut body = vec![0u8; length.min(65536)];
            if !read_exact(pipe, &mut body) {
                break;
            }
            let payload: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let at = started.elapsed().as_secs_f64();
            if op == 0 {
                println!("[{at:>8.3}] handshake client_id={}", payload["client_id"]);
                send(pipe, 1, &json!({ "cmd": "DISPATCH", "evt": "READY", "data": { "v": 1 } }));
            } else {
                match payload["args"].get("activity") {
                    Some(activity) => println!("[{at:>8.3}] activity {activity}"),
                    None => println!("[{at:>8.3}] activity cleared"),
                }
                send(pipe, 1, &json!({ "cmd": payload["cmd"], "nonce": payload["nonce"], "data": {} }));
            }
            let _ = std::io::stdout().flush();
        }
        println!("[{:>8.3}] client disconnected", started.elapsed().as_secs_f64());
        unsafe {
            DisconnectNamedPipe(pipe);
            CloseHandle(pipe);
        }
    }
}
