use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime};

use calloop::channel::Sender;

#[derive(Debug, Clone, Copy)]
pub struct CursorUpdate {
    pub x: f64,
    pub y: f64,
}

/// Follows the cursor using Mango's IPC (`get cursorpos`).
///
/// The query is a tiny local Unix socket roundtrip, so polling at display rate
/// is cheap and works regardless of which window or layer is under the pointer.
pub fn spawn_watcher(sender: Sender<CursorUpdate>) {
    thread::Builder::new()
        .name("cursor-watcher".into())
        .spawn(move || watch(sender))
        .expect("ascii-eye: failed to spawn cursor thread");
}

fn watch(sender: Sender<CursorUpdate>) {
    let mut cached: Option<PathBuf> = None;
    let mut last: Option<(f64, f64)> = None;

    loop {
        let mut result: Option<(PathBuf, String)> = None;

        if let Some(path) = cached.clone() {
            match query_cursor(&path) {
                Ok(resp) => result = Some((path, resp)),
                Err(_) => cached = None,
            }
        }

        if result.is_none() {
            for path in socket_candidates() {
                if let Ok(resp) = query_cursor(&path) {
                    cached = Some(path.clone());
                    result = Some((path, resp));
                    break;
                }
            }
        }

        let mut ok = false;
        let mut moved = false;
        if let Some((_, resp)) = result {
            if let (Some(x), Some(y)) = (json_number(&resp, "x"), json_number(&resp, "y")) {
                ok = true;
                let changed = match last {
                    None => true,
                    Some((lx, ly)) => (x - lx).abs() > 0.05 || (y - ly).abs() > 0.05,
                };
                if changed {
                    moved = last.is_some();
                    last = Some((x, y));
                    if sender.send(CursorUpdate { x, y }).is_err() {
                        return;
                    }
                }
            }
        }

        // Track at display rate while the pointer moves, then back off so an
        // idle desktop costs almost nothing.
        thread::sleep(if !ok {
            Duration::from_millis(250)
        } else if moved {
            Duration::from_millis(14)
        } else {
            Duration::from_millis(55)
        });
    }
}

fn query_cursor(path: &Path) -> std::io::Result<String> {
    let mut stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(Duration::from_millis(120)))?;
    stream.set_write_timeout(Some(Duration::from_millis(120)))?;
    stream.write_all(b"get cursorpos\n")?;
    let mut out = String::new();
    stream.read_to_string(&mut out)?;
    if out.contains("\"error\"") {
        return Err(std::io::Error::other("ipc error"));
    }
    Ok(out)
}

fn socket_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();

    if let Some(path) = std::env::var_os("MANGO_INSTANCE_SIGNATURE") {
        let path = PathBuf::from(path);
        if path.exists() {
            out.push(path);
        }
    }

    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);

    let mut found: Vec<(SystemTime, PathBuf)> = Vec::new();
    if let Ok(entries) = fs::read_dir(&runtime) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("mango-") && name.ends_with(".sock") {
                let path = entry.path();
                let mtime = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                found.push((mtime, path));
            }
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, path) in found {
        if !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

fn json_number(src: &str, key: &str) -> Option<f64> {
    let needle = format!("\"{key}\":");
    let start = src.find(&needle)? + needle.len();
    let rest = src[start..].trim_start();
    let end = rest
        .char_indices()
        .find(|(_, c)| {
            !(c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E'))
        })
        .map(|(i, _)| i)
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}
