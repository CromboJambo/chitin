//! `chitin-ctl` — CLI client for the chitin compositor control endpoint.
//!
//! The agent/human bridge to a running session: thin Unix-socket JSON-RPC 2.0
//! client over the same newline-delimited protocol the web console proxies.
//! Socket path: `$CHITIN_CONTROL_SOCKET`, else `/run/chitin/control.sock`.
//!
//! ```text
//! chitin-ctl list-windows
//! chitin-ctl screenshot --out frame.png
//! chitin-ctl logs 100
//! chitin-ctl focus 3 | close 3
//! chitin-ctl inject-input '{"type":"key","key":"..."}'   (InputEvent shape)
//! chitin-ctl set-output '{"width":1920,"height":1080}'   (OutputConfig shape)
//! ```
//!
//! Exit codes: 0 success, 1 connection/RPC failure. Result JSON goes to
//! stdout; `screenshot` writes the PNG when `--out` is given.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;

/// Socket path: env override first, then the server's default.
fn socket_path() -> String {
    std::env::var("CHITIN_CONTROL_SOCKET")
        .unwrap_or_else(|_| "/run/chitin/control.sock".to_string())
}

/// One JSON-RPC call; returns the `result` value or exits on error.
fn call(method: &str, params: serde_json::Value) -> serde_json::Value {
    let path = socket_path();
    let mut stream = match UnixStream::connect(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("chitin-ctl: cannot connect to {path}: {e}");
            eprintln!("hint: is a compositor session running? (CHITIN_CONTROL_SOCKET)");
            std::process::exit(1);
        }
    };
    let req = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": params,
    });
    if let Err(e) = (|| -> std::io::Result<()> {
        serde_json::to_writer(&mut stream, &req)?;
        stream.write_all(b"\n")?;
        stream.flush()
    })() {
        eprintln!("chitin-ctl: write failed: {e}");
        std::process::exit(1);
    }

    let mut line = String::new();
    if let Err(e) = BufReader::new(stream).read_line(&mut line) {
        eprintln!("chitin-ctl: read failed: {e}");
        std::process::exit(1);
    }
    let resp: serde_json::Value = match serde_json::from_str(line.trim()) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("chitin-ctl: malformed response: {e}");
            std::process::exit(1);
        }
    };
    if let Some(err) = resp.get("error") {
        eprintln!("chitin-ctl: RPC error: {err}");
        std::process::exit(1);
    }
    resp.get("result").cloned().unwrap_or(serde_json::Value::Null)
}

fn usage() -> ! {
    eprintln!(
        "usage: chitin-ctl <command> [args]\n\n\
         commands:\n\
         \x20 list-windows                  list mapped windows\n\
         \x20 screenshot [--out FILE.png]   capture the current frame\n\
         \x20 logs [N]                      last N log lines (default 50)\n\
         \x20 focus <ID>                    focus a window\n\
         \x20 close <ID>                    close a window\n\
         \x20 inject-input <JSON>           InputEvent payload\n\
         \x20 set-output <JSON>             OutputConfig payload"
    );
    std::process::exit(1);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        usage();
    }
    match args[0].as_str() {
        "list-windows" => {
            let r = call("list_windows", serde_json::json!([]));
            println!("{}", serde_json::to_string_pretty(&r).unwrap());
        }
        "screenshot" => {
            let mut out: Option<&String> = None;
            let mut i = 1;
            while i < args.len() {
                if args[i] == "--out" && i + 1 < args.len() {
                    out = Some(&args[i + 1]);
                    i += 2;
                } else {
                    eprintln!("chitin-ctl: unknown screenshot arg '{}'", args[i]);
                    std::process::exit(1);
                }
            }
            let r = call("screenshot", serde_json::json!([]));
            match (out, r.get("data_base64").and_then(|v| v.as_str())) {
                (Some(path), Some(b64)) => {
                    let bytes = decode_b64(b64);
                    match std::fs::write(Path::new(path), bytes) {
                        Ok(()) => println!(
                            "saved {} ({}x{})",
                            path,
                            r["width"].as_u64().unwrap_or(0),
                            r["height"].as_u64().unwrap_or(0)
                        ),
                        Err(e) => {
                            eprintln!("chitin-ctl: write failed: {e}");
                            std::process::exit(1);
                        }
                    }
                }
                _ => {
                    // No --out or no image data: print metadata only.
                    let mut meta = r.clone();
                    if let Some(obj) = meta.as_object_mut() {
                        obj.remove("data_base64");
                    }
                    println!("{}", serde_json::to_string_pretty(&meta).unwrap());
                }
            }
        }
        "logs" => {
            let n: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(50);
            let r = call("get_logs", serde_json::json!([n]));
            println!("{}", serde_json::to_string_pretty(&r).unwrap());
        }
        "focus" | "close" => {
            let id: u64 = match args.get(1).and_then(|s| s.parse().ok()) {
                Some(id) => id,
                None => {
                    eprintln!("chitin-ctl: {} requires a window id", args[0]);
                    std::process::exit(1);
                }
            };
            let method = if args[0] == "focus" { "focus_window" } else { "close_window" };
            call(method, serde_json::json!([id]));
            println!("ok");
        }
        "inject-input" | "set-output" => {
            let raw = match args.get(1) {
                Some(r) => r,
                None => {
                    eprintln!("chitin-ctl: {} requires a JSON payload", args[0]);
                    std::process::exit(1);
                }
            };
            let payload: serde_json::Value = match serde_json::from_str(raw) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("chitin-ctl: invalid JSON: {e}");
                    std::process::exit(1);
                }
            };
            let method = if args[0] == "inject-input" { "inject_input" } else { "set_output_config" };
            call(method, serde_json::json!([payload]));
            println!("ok");
        }
        _ => usage(),
    }
}

/// Minimal standard base64 decoder (no external crate for one use site).
fn decode_b64(input: &str) -> Vec<u8> {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut lookup = [255u8; 256];
    let mut i = 0;
    while i < 64 {
        lookup[T[i] as usize] = i as u8;
        i += 1;
    }
    let bytes: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'=')
        .collect();
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let mut buf: u32 = 0;
    let mut bits = 0;
    for b in bytes {
        let v = lookup[b as usize];
        if v == 255 {
            continue;
        }
        buf = (buf << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_base64_png_header() {
        // "\x89PNG" in base64 is iVBORw0...
        let decoded = decode_b64("iVBORw0KGgo=");
        assert_eq!(&decoded[..4], b"\x89PNG");
    }

    #[test]
    fn socket_path_prefers_env() {
        std::env::set_var("CHITIN_CONTROL_SOCKET", "/tmp/test-ch.sock");
        assert_eq!(socket_path(), "/tmp/test-ch.sock");
        std::env::remove_var("CHITIN_CONTROL_SOCKET");
        assert_eq!(socket_path(), "/run/chitin/control.sock");
    }
}