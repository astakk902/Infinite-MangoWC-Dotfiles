//! Helpers to launch and toggle the standalone `infinite-launcher` binary.
//!
//! The launcher runs in its own process (and Wayland surface) with a
//! single-instance toggle socket in `$XDG_RUNTIME_DIR`.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub fn socket_path() -> PathBuf {
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(dir).join("infinite-launcher.sock")
}

pub fn is_running() -> bool {
    UnixStream::connect(socket_path()).is_ok()
}

fn binary_path() -> PathBuf {
    let exe = std::env::current_exe().ok();
    let sibling = exe
        .as_ref()
        .and_then(|e| e.parent().map(|p| p.join("infinite-launcher")))
        .filter(|p| p.is_file());
    sibling.unwrap_or_else(|| PathBuf::from("infinite-launcher"))
}

/// Spawns the launcher without checking whether it is already running.
pub fn spawn() -> Result<(), String> {
    Command::new(binary_path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("não foi possível abrir o launcher: {e}"))
}

/// Opens the launcher, or closes the running instance when toggled again.
pub fn toggle() -> Result<&'static str, String> {
    if let Ok(mut s) = UnixStream::connect(socket_path()) {
        let _ = s.write_all(b"close");
        return Ok("close");
    }
    spawn()?;
    Ok("open")
}
