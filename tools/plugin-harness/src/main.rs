//! Runs the Studio plugin's real Luau modules with Studio's APIs replaced by
//! small mocks (`mocks.luau`), talking HTTP to a real companion.
//!
//! Usage: plugin-harness <plugin src dir> <scenario.luau> <port> <pairing code>

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use mlua::{Lua, Table, Value};
use serde_json::{Map, Number};

fn to_json(value: &Value) -> serde_json::Value {
    match value {
        Value::Nil => serde_json::Value::Null,
        Value::Boolean(b) => serde_json::Value::Bool(*b),
        Value::Integer(i) => serde_json::Value::Number((*i).into()),
        // Roblox writes integral numbers without a fraction, as JSON integers.
        Value::Number(n) if n.fract() == 0.0 && n.abs() < 9.0e15 => serde_json::Value::Number((*n as i64).into()),
        Value::Number(n) => Number::from_f64(*n).map(serde_json::Value::Number).unwrap_or(serde_json::Value::Null),
        Value::String(s) => serde_json::Value::String(s.to_string_lossy()),
        Value::Table(t) => {
            let length = t.raw_len();
            if length > 0 {
                serde_json::Value::Array((1..=length).map(|i| to_json(&t.raw_get::<Value>(i).unwrap_or(Value::Nil))).collect())
            } else {
                let mut map = Map::new();
                for pair in t.clone().pairs::<String, Value>() {
                    if let Ok((key, value)) = pair {
                        map.insert(key, to_json(&value));
                    }
                }
                serde_json::Value::Object(map)
            }
        }
        _ => serde_json::Value::Null,
    }
}

fn from_json(lua: &Lua, value: &serde_json::Value) -> mlua::Result<Value> {
    Ok(match value {
        serde_json::Value::Null => Value::Nil,
        serde_json::Value::Bool(b) => Value::Boolean(*b),
        serde_json::Value::Number(n) => Value::Number(n.as_f64().unwrap_or(0.0)),
        serde_json::Value::String(s) => Value::String(lua.create_string(s)?),
        serde_json::Value::Array(items) => {
            let table = lua.create_table()?;
            for (i, item) in items.iter().enumerate() {
                table.raw_set(i + 1, from_json(lua, item)?)?;
            }
            Value::Table(table)
        }
        serde_json::Value::Object(map) => {
            let table = lua.create_table()?;
            for (key, item) in map {
                table.raw_set(key.as_str(), from_json(lua, item)?)?;
            }
            Value::Table(table)
        }
    })
}

/// Minimal blocking HTTP/1.1 client, enough for the loopback API. Status 0 means "could not connect".
fn http(method: &str, url: &str, headers: &serde_json::Value, body: &str) -> (u16, String) {
    let Some(rest) = url.strip_prefix("http://") else {
        return (0, String::new());
    };
    let (host, path) = rest.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((rest, "/".into()));
    let Ok(mut stream) = TcpStream::connect(host) else {
        return (0, String::new());
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut request = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: RobloxStudio/WinInet\r\nContent-Length: {}\r\n", body.len());
    if let Some(map) = headers.as_object() {
        for (name, value) in map {
            request.push_str(&format!("{name}: {}\r\n", value.as_str().unwrap_or("")));
        }
    }
    request.push_str("\r\n");
    request.push_str(body);
    if stream.write_all(request.as_bytes()).is_err() {
        return (0, String::new());
    }
    let mut reply = String::new();
    let _ = stream.read_to_string(&mut reply);
    let status = reply.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let body = reply.split_once("\r\n\r\n").map(|(_, b)| b.to_owned()).unwrap_or_default();
    (status, body)
}

fn list_files(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            list_files(root, &path, out);
        } else if path.extension().is_some_and(|e| e == "luau") {
            out.push(path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
        }
    }
}

fn main() -> mlua::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let (src, scenario, port, code) = (PathBuf::from(&args[1]), PathBuf::from(&args[2]), &args[3], &args[4]);
    let lua = Lua::new();
    let globals = lua.globals();

    let root = src.clone();
    globals.set("__read_file", lua.create_function(move |_, path: String| Ok(std::fs::read_to_string(root.join(path)).unwrap_or_default()))?)?;
    globals.set(
        "__load",
        lua.create_function(|lua, (source, name, env): (String, String, Table)| lua.load(source).set_name(name).set_environment(env).into_function())?,
    )?;
    globals.set("__json_encode", lua.create_function(|_, value: Value| Ok(to_json(&value).to_string()))?)?;
    globals.set(
        "__json_decode",
        lua.create_function(|lua, text: String| {
            let value: serde_json::Value = serde_json::from_str(&text).map_err(mlua::Error::external)?;
            from_json(lua, &value)
        })?,
    )?;
    globals.set(
        "__http",
        lua.create_function(|_, (method, url, headers, body): (String, String, String, String)| {
            let headers: serde_json::Value = serde_json::from_str(&headers).unwrap_or_default();
            let (status, reply) = http(&method, &url, &headers, &body);
            let path = url.splitn(4, '/').nth(3).unwrap_or("");
            println!("HTTP {method} /{path} {status} {body}");
            let body = reply;
            Ok((status, body))
        })?,
    )?;
    globals.set("RealSleep", lua.create_function(|_, seconds: f64| {
        std::thread::sleep(Duration::from_secs_f64(seconds));
        Ok(())
    })?)?;
    let mut files = Vec::new();
    list_files(&src, &src, &mut files);
    files.sort();
    globals.set("__files", files)?;
    globals.set("PORT", port.parse::<f64>().unwrap_or(47821.0))?;
    globals.set("PAIR_CODE", code.as_str())?;

    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    lua.load(std::fs::read_to_string(here.join("mocks.luau")).expect("mocks.luau")).set_name("mocks").exec()?;
    let result = lua.load(std::fs::read_to_string(&scenario).expect("scenario")).set_name("scenario").exec();
    if let Err(error) = result {
        eprintln!("SCENARIO FAILED:\n{error}");
        std::process::exit(1);
    }
    println!("SCENARIO PASSED");
    Ok(())
}
