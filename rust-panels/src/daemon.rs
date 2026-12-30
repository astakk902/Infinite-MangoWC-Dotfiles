//! Single-process shell daemon supervising all Wayland layer surfaces.
//!
//! Every surface runs in its own thread (each with its own Wayland connection)
//! while sharing one `Arc<Core>`.  The supervisor respawns the bar, dock and
//! frame strips whenever their geometry depends on new configuration, and
//! creates the overlay on demand only while it is open.

use crate::core::{self, Core};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::UnixListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

static SIGNAL_STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_sig: libc::c_int) {
    SIGNAL_STOP.store(true, Ordering::Relaxed);
}

fn install_signal_handlers() {
    unsafe {
        libc::signal(libc::SIGTERM, on_signal as extern "C" fn(libc::c_int) as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_signal as extern "C" fn(libc::c_int) as *const () as libc::sighandler_t);
        libc::signal(libc::SIGHUP, on_signal as extern "C" fn(libc::c_int) as *const () as libc::sighandler_t);
        // Never die because a client disconnects mid-write.
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }
}

struct Surface {
    handle: Option<JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    started: Instant,
    label: &'static str,
}

impl Surface {
    fn empty(label: &'static str) -> Self {
        Self {
            handle: None,
            stop: Arc::new(AtomicBool::new(false)),
            started: Instant::now(),
            label,
        }
    }

    fn alive(&mut self) -> bool {
        if let Some(h) = &self.handle {
            if h.is_finished() {
                // Reap the finished thread.
                if let Some(h) = self.handle.take() {
                    let _ = h.join();
                }
                return false;
            }
            true
        } else {
            false
        }
    }

    fn spawn_with(&mut self, label: &'static str, f: impl FnOnce(Arc<AtomicBool>) -> JoinHandle<()>) {
        self.label = label;
        self.stop = Arc::new(AtomicBool::new(false));
        self.started = Instant::now();
        let handle = f(self.stop.clone());
        self.handle = Some(handle);
    }

    /// Ask the thread to exit, then reap it if it already finished.
    fn request_stop(&mut self) {
        if self.handle.is_some() {
            self.stop.store(true, Ordering::Relaxed);
        }
    }

    /// True when a just-restarted surface keeps dying immediately (e.g. no
    /// compositor); used to apply a small backoff and avoid busy loops.
    fn can_respawn(&self) -> bool {
        self.started.elapsed() >= Duration::from_millis(600)
    }

    fn stop_and_join(&mut self) {
        self.request_stop();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

struct Supervisor {
    core: Arc<Core>,
    cfg: crate::config::Config,
    cfg_rev: u64,
    bar: Surface,
    dock: Surface,
    frames: [Surface; 4],
    overlay: Surface,
    overlay_closed_at: Option<Instant>,
}

impl Supervisor {
    fn new(core: Arc<Core>) -> Self {
        let cfg = core.cfg();
        let cfg_rev = core.config_rev.load(Ordering::Relaxed);
        Self {
            core,
            cfg,
            cfg_rev,
            bar: Surface::empty("bar"),
            dock: Surface::empty("dock"),
            frames: [
                Surface::empty("frame-top"),
                Surface::empty("frame-bottom"),
                Surface::empty("frame-left"),
                Surface::empty("frame-right"),
            ],
            overlay: Surface::empty("panel"),
            overlay_closed_at: None,
        }
    }

    fn refresh_cfg(&mut self) {
        let rev = self.core.config_rev.load(Ordering::Relaxed);
        if rev != self.cfg_rev {
            self.cfg_rev = rev;
            self.cfg = self.core.cfg();
        }
    }

    fn spawn_bar(&mut self) {
        let core = self.core.clone();
        self.bar
            .spawn_with("bar", move |stop| crate::bar::spawn(core, stop));
    }

    fn spawn_dock(&mut self) {
        let core = self.core.clone();
        self.dock
            .spawn_with("dock", move |stop| crate::dock::spawn(core, stop));
    }

    fn spawn_frame(&mut self, idx: usize) {
        use crate::frame::Edge;
        let edge = match idx {
            0 => Edge::Top,
            1 => Edge::Bottom,
            2 => Edge::Left,
            _ => Edge::Right,
        };
        let core = self.core.clone();
        self.frames[idx].spawn_with(frame_label(edge), move |stop| {
            crate::frame::spawn(core, stop, edge)
        });
    }

    fn supervise(&mut self) {
        self.refresh_cfg();

        // Overlay: spawn on demand only while open; reap it promptly once the
        // panel was closed so its thread and Wayland surface are released.
        let open = self.core.overlay_open();
        if open {
            self.overlay_closed_at = None;
            if !self.overlay.alive() && self.overlay.can_respawn() {
                let core = self.core.clone();
                self.overlay
                    .spawn_with("panel", move |stop| crate::overlay::spawn(core, stop));
            }
        } else if self.overlay.handle.is_some() {
            // Give the panel a short grace period to play its closing
            // animation (OPEN_T -> 0) before forcing the thread to stop.
            let closed_at = *self.overlay_closed_at.get_or_insert_with(Instant::now);
            let grace = if self.cfg.general.animations {
                Duration::from_millis(280)
            } else {
                Duration::from_millis(30)
            };
            if closed_at.elapsed() >= grace {
                self.overlay.request_stop();
            }
            let _ = self.overlay.alive();
            if self.overlay.handle.is_none() {
                self.overlay_closed_at = None;
            }
        }

        // Bar always exists; it self-terminates when mode/height changes.
        if !self.bar.alive() && self.bar.can_respawn() {
            self.spawn_bar();
        }

        // Dock only when enabled.
        if self.cfg.dock.enabled {
            if !self.dock.alive() && self.dock.can_respawn() {
                self.spawn_dock();
            }
        } else if self.dock.handle.is_some() {
            self.dock.request_stop();
            self.dock.alive();
        }

        // Frame strips for bar mode "frame".
        if self.cfg.bar.mode == "frame" {
            for i in 0..4 {
                if !self.frames[i].alive() && self.frames[i].can_respawn() {
                    self.spawn_frame(i);
                }
            }
        } else {
            for f in &mut self.frames {
                if f.handle.is_some() {
                    f.request_stop();
                    f.alive();
                }
            }
        }
    }

    fn shutdown(&mut self) {
        self.bar.request_stop();
        self.dock.request_stop();
        self.overlay.request_stop();
        for f in &mut self.frames {
            f.request_stop();
        }
        // Surfaces wake on their 100 ms poll; join them so everything cleans up.
        self.overlay.stop_and_join();
        self.dock.stop_and_join();
        for f in &mut self.frames {
            f.stop_and_join();
        }
        self.bar.stop_and_join();
    }
}

fn frame_label(edge: crate::frame::Edge) -> &'static str {
    match edge {
        crate::frame::Edge::Top => "frame-top",
        crate::frame::Edge::Bottom => "frame-bottom",
        crate::frame::Edge::Left => "frame-left",
        crate::frame::Edge::Right => "frame-right",
    }
}

fn handle_client(core: &Core, stream: std::os::unix::net::UnixStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
        return;
    }
    let response = core.handle_ipc(line.trim());
    let mut out = stream;
    let _ = out.write_all(response.as_bytes());
    let _ = out.flush();
}

fn pid_file() -> std::path::PathBuf {
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    std::path::PathBuf::from(dir).join("infinite-shell.pid")
}

pub fn run() -> Result<(), String> {
    install_signal_handlers();
    let core = Core::init();

    let sock = core::socket_path();
    if let Some(parent) = sock.parent() {
        let _ = fs::create_dir_all(parent);
    }
    // Remove a stale socket left by a previous crash.
    let _ = fs::remove_file(&sock);

    let listener = UnixListener::bind(&sock)
        .map_err(|e| format!("não foi possível abrir {}: {e}", sock.display()))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("listener: {e}"))?;
    let _ = fs::write(pid_file(), format!("{}\n", std::process::id()));

    let mut sup = Supervisor::new(core.clone());
    sup.supervise();
    // Optional auto-lock (ext-idle-notify-v1).
    let _idle_monitor = crate::idle::spawn_monitor();

    let fd = listener.as_raw_fd();
    let mut pollfd = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };

    while !core.quitting() && !SIGNAL_STOP.load(Ordering::Relaxed) {
        pollfd.revents = 0;
        // 80 ms while the overlay is open/closing so it reacts quickly; 250 ms
        // otherwise (IPC connections wake poll immediately either way).
        let timeout = if core.overlay_open() || sup.overlay.handle.is_some() {
            80
        } else {
            250
        };
        let rc = unsafe { libc::poll(&mut pollfd, 1, timeout) };
        if rc > 0 && (pollfd.revents & libc::POLLIN) != 0 {
            loop {
                match listener.accept() {
                    Ok((stream, _)) => handle_client(&core, stream),
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => break,
                }
            }
        }
        sup.supervise();
        // Keep the shared state fresh even if every surface is hidden.
        core.tick();
    }

    sup.shutdown();
    core.shutdown();
    let _ = fs::remove_file(&sock);
    let _ = fs::remove_file(pid_file());
    Ok(())
}

/// Returns true if another daemon instance appears to be alive.
pub fn is_running() -> bool {
    let sock = core::socket_path();
    std::os::unix::net::UnixStream::connect(sock).is_ok()
}
