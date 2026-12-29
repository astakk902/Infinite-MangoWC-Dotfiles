//! Automatic screen locking through Linux's `ext-idle-notify-v1` protocol.
//!
//! Only spawned when `lock.idle_timeout_secs` is greater than zero.  It uses
//! its own tiny Wayland connection (no surfaces, one seat listener) so it adds
//! practically no memory/CPU when the compositor supports the protocol.

use crate::config::Config;
use std::thread;

pub fn spawn_monitor() -> Option<thread::JoinHandle<()>> {
    let timeout = Config::load().lock.idle_timeout_secs;
    if timeout == 0 {
        return None;
    }
    thread::Builder::new()
        .name("idle-monitor".into())
        .spawn(move || {
            let _ = run(timeout);
        })
        .ok()
}

fn run(timeout_secs: u64) -> Result<(), ()> {
    use wayland_client::globals::{registry_queue_init, GlobalListContents};
    use wayland_client::protocol::wl_registry::WlRegistry;
    use wayland_client::protocol::wl_seat::WlSeat;
    use wayland_client::{delegate_noop, Connection, Dispatch, Proxy, QueueHandle};
    use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::{
        ExtIdleNotificationV1, Event as IdleEvent,
    };
    use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notifier_v1::ExtIdleNotifierV1;

    struct IdleState {
        locked: bool,
    }

    impl Dispatch<WlRegistry, GlobalListContents> for IdleState {
        fn event(
            _: &mut Self,
            _: &WlRegistry,
            _: <WlRegistry as Proxy>::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }
    delegate_noop!(IdleState: ignore WlSeat);
    delegate_noop!(IdleState: ignore ExtIdleNotifierV1);

    impl Dispatch<ExtIdleNotificationV1, ()> for IdleState {
        fn event(
            state: &mut Self,
            _: &ExtIdleNotificationV1,
            event: IdleEvent,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                IdleEvent::Idled => {
                    if !state.locked {
                        state.locked = true;
                        crate::core::spawn_lock_screen();
                    }
                }
                IdleEvent::Resumed => {
                    state.locked = false;
                }
                _ => {}
            }
        }
    }

    let conn = Connection::connect_to_env().map_err(|_| ())?;
    let (globals, mut queue) = registry_queue_init::<IdleState>(&conn).map_err(|_| ())?;
    let qh = queue.handle();
    let notifier: ExtIdleNotifierV1 = globals.bind(&qh, 1..=2, ()).map_err(|_| ())?;
    let seat: WlSeat = globals.bind(&qh, 1..=9, ()).map_err(|_| ())?;
    let mut state = IdleState { locked: false };
    let ms = timeout_secs.saturating_mul(1000).min(u32::MAX as u64) as u32;
    let _notification = notifier.get_idle_notification(ms, &seat, &qh, ());
    // Flush the requests and keep processing events for the session lifetime.
    let _ = conn.flush();
    loop {
        if queue.blocking_dispatch(&mut state).is_err() {
            return Ok(());
        }
    }
}
