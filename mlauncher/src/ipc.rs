use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

pub fn socket_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    // One instance per Wayland display so nested sessions do not toggle
    // each other.
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "default".into());
    let display = display.replace('/', "_");
    dir.join(format!("mlauncher-{display}.sock"))
}

/// If another instance is already open, ask it to close and report success.
pub fn try_toggle() -> bool {
    let Ok(mut stream) = UnixStream::connect(socket_path()) else {
        return false;
    };
    let _ = stream.write_all(b"toggle\n");
    true
}

pub fn bind_listener() -> Option<UnixListener> {
    let path = socket_path();
    let _ = std::fs::remove_file(&path);
    match UnixListener::bind(&path) {
        Ok(listener) => {
            let _ = listener.set_nonblocking(true);
            Some(listener)
        }
        Err(err) => {
            eprintln!("mlauncher: cannot bind {}: {err}", path.display());
            None
        }
    }
}

pub fn cleanup() {
    let _ = std::fs::remove_file(socket_path());
}

/// Drain a toggle request; returns true when the launcher should close.
pub fn read_toggle(listener: &UnixListener) -> bool {
    let Ok((mut stream, _)) = listener.accept() else {
        return false;
    };
    let mut buf = [0u8; 32];
    let n = stream.read(&mut buf).unwrap_or(0);
    buf[..n].starts_with(b"toggle")
}
