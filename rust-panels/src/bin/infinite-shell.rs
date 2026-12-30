//! Infinite Shell control CLI and daemon entry point.

use rust_panels::config::{self, Config};
use rust_panels::core as shell_core;
use rust_panels::equalizer::EQ_PRESETS;
use rust_panels::system::{LIGHT_MODES, POWER_MODES};
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn version() -> &'static str {
    // Shell branding: "Pulsar Shell" with version "Nebulosa V1.0".
    "Nebulosa V1.0"
}

fn print_help() {
    println!(
        "Pulsar Shell {ver} — shell Wayland leve em Rust

USO:
  infinite-shell daemon                  inicia o daemon (barra, dock, moldura, overlay)
  infinite-shell toggle [aba]            alterna o painel (ou uma aba específica)
  infinite-shell panel [aba]             alias de toggle
  infinite-shell open [aba]              abre o painel
  infinite-shell close                   fecha o painel
  infinite-shell tab <aba>               troca a aba ativa
  infinite-shell launcher                abre/fecha o launcher de aplicativos
  infinite-shell status                  mostra o estado do daemon
  infinite-shell reload                  recarrega a configuração
  infinite-shell quit                    encerra o daemon
  infinite-shell lock                    bloqueia a tela (infinite-lock)
  infinite-shell picker                  abre/fecha o seletor de wallpapers
  infinite-shell wallpaper [caminho]     aplica um wallpaper (ou abre o picker)
  infinite-shell brightness up|down|N    ajusta o brilho
  infinite-shell volume up|down|mute|N   ajusta o volume
  infinite-shell power <modo>            economy | balanced | performance
  infinite-shell light <modo>            normal | light | ultra
  infinite-shell eq <on|off|preset>      equalizador (bass, voice, rock, ...)
  infinite-shell palette [adaptive on|off]
  infinite-shell notify <mensagem>       mostra um aviso no shell
  infinite-shell setup                   cria configuração e verifica dependências
  infinite-shell install [args]          abre o instalador interativo
  infinite-shell helper <ação>           operações privilegiadas (backlight, service)
  infinite-shell --version | --help

ABAS: control, appearance, wallpaper, bar, dock, cursor, desktop, workspaces,
      windows, effects, launcher, monitors, keyboard, mouse, audio, network,
      notifications, power, privacy, accessibility, language, extensions, apps,
      session, advanced, about, music, profile, widgets, system

O launcher de aplicativos (infinite-launcher) é um app independente, aberto
pelo primeiro ícone da barra ou por 'infinite-shell toggle launcher' (Super+D).",
        ver = version()
    );
}

fn print_helper() {
    println!(
    "infinite-shell helper — ações privilegiadas (executar como root/sudo)

  helper power <modo>          governador de CPU e platform_profile
  helper light <modo>          ajustes de sysctl dos modos leve/ultra
  helper backlight             instala regra udev para brilho sem root
  helper service <init> <ação> controla o serviço infinite-shell (systemd|openrc)
  helper status                mostra euid e estado do serviço"
    );
}

fn picker_socket() -> PathBuf {
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(dir).join("wallpaper-picker.sock")
}

fn toggle_picker() -> Result<String, String> {
    if let Ok(mut s) = UnixStream::connect(picker_socket()) {
        let _ = s.write_all(b"close");
        return Ok("ok picker".into());
    }
    let exe = std::env::current_exe().ok();
    let sibling = exe
        .as_ref()
        .and_then(|e| e.parent().map(|p| p.join("wallpaper-picker")))
        .filter(|p| p.is_file());
    let prog = sibling.unwrap_or_else(|| PathBuf::from("wallpaper-picker"));
    Command::new(prog)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("não foi possível abrir o seletor: {e}"))?;
    Ok("ok picker".into())
}

fn toggle_launcher() -> Result<String, String> {
    match rust_panels::launcher::toggle()? {
        "open" => Ok("ok launcher aberto".into()),
        _ => Ok("ok launcher fechado".into()),
    }
}

fn open_launcher() -> Result<String, String> {
    if rust_panels::launcher::is_running() {
        return Ok("ok launcher já aberto".into());
    }
    rust_panels::launcher::spawn()?;
    Ok("ok launcher aberto".into())
}

fn daemon_alive() -> bool {
    UnixStream::connect(shell_core::socket_path()).is_ok()
}

fn start_daemon_bg() -> Result<(), String> {
    if daemon_alive() {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Command::new(exe)
        .arg("daemon")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("não foi possível iniciar o daemon: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if daemon_alive() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    Err("o daemon não respondeu a tempo".into())
}

fn ipc(cmd: &str, autostart: bool) -> Result<String, String> {
    match shell_core::ipc_send(cmd) {
        Ok(r) => Ok(r),
        Err(e) => {
            if !autostart {
                return Err(e);
            }
            start_daemon_bg()?;
            // Tiny retry in case the listener woke just after bind.
            let mut last = String::new();
            for _ in 0..10 {
                match shell_core::ipc_send(cmd) {
                    Ok(r) => return Ok(r),
                    Err(err) => {
                        last = err;
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
            }
            Err(last)
        }
    }
}

fn done(res: Result<String, String>) -> ! {
    match res {
        Ok(r) => {
            let trimmed = r.trim();
            if let Some(msg) = trimmed.strip_prefix("err ") {
                eprintln!("infinite-shell: {msg}");
                std::process::exit(1);
            }
            if !trimmed.is_empty() {
                println!("{trimmed}");
            }
            std::process::exit(0);
        }
        Err(e) => {
            eprintln!("infinite-shell: {e}");
            std::process::exit(1);
        }
    }
}

fn cmd_setup() -> Result<(), String> {
    let cfg_path = config::config_path();
    let fresh = !cfg_path.exists();
    let cfg = Config::load();
    config::Config::save(&cfg);
    rust_panels::palette::ensure_setup();
    rust_panels::palette::sync_matugen_config(&cfg);
    let script = rust_panels::wallpaper::ensure_script();
    let wp_dir = config::wallpaper_dir(&cfg);
    let _ = std::fs::create_dir_all(&wp_dir);
    println!("Pulsar Shell — configuração");
    println!("  config:    {} ({})", cfg_path.display(), if fresh { "criado" } else { "mantido" });
    println!("  paleta:    {}", config::palette_state_path().display());
    println!("  wallpaper: {}", config::wallpaper_state_path().display());
    println!("  matugen:   {}", rust_panels::palette::matugen_config_path().display());
    println!("  wallpaper.sh: {}", script.display());
    println!("  pasta de wallpapers: {}", wp_dir.display());
    println!("\nVerificação do ambiente:");
    let wayland = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    println!(
        "  Wayland:   {}",
        if wayland.is_empty() { "não definido (defina WAYLAND_DISPLAY)".to_string() } else { wayland }
    );
    for tool in ["matugen", "cava", "flock", "curl", "jq", "convert", "pamixer", "wpctl", "pactl", "pw-cli"] {
        let found = which(tool);
        println!("  {:<10} {}", format!("{tool}:"), if found { "ok" } else { "ausente (opcional)" });
    }
    if which("matugen") {
        let source = if cfg.palette.adaptive && cfg.palette.source == "wallpaper" {
            "wallpaper atual"
        } else {
            "cor fixa"
        };
        match rust_panels::palette::apply_current_palette(&cfg) {
            Ok(()) => println!(
                "  paleta Matugen gerada a partir de {} para {}",
                source,
                config::colors_path().display()
            ),
            Err(e) => println!("  aviso Matugen: {}", e.lines().last().unwrap_or(&e)),
        }
    }
    // Report compositor integration status without modifying user files.
    let mango_cfg = config::home().join(".config/mango/config.conf");
    if let Ok(text) = std::fs::read_to_string(&mango_cfg) {
        let active = text
            .lines()
            .any(|l| !l.trim_start().starts_with('#') && l.contains("infinite-shell daemon"));
        println!(
            "  sessão Mango: {}",
            if active {
                "infinite-shell daemon já configurado"
            } else {
                "adicione `exec_once=infinite-shell daemon` em ~/.config/mango/config.conf (ou rode `infinite-shell install`)"
            }
        );
    }
    if let Some(wm) = std::env::var_os("XDG_CURRENT_DESKTOP") {
        println!("  desktop:   {}", wm.to_string_lossy());
    }
    Ok(())
}

fn which(prog: &str) -> bool {
    std::env::var("PATH")
        .map(|p| p.split(':').any(|d| PathBuf::from(d).join(prog).is_file()))
        .unwrap_or(false)
}

fn helper(args: &[String]) -> Result<(), String> {
    let action = args.first().map(String::as_str).unwrap_or("");
    match action {
        "" | "-h" | "--help" => {
            print_helper();
            Ok(())
        }
        "power" | "light" => {
            if unsafe { libc::geteuid() } != 0 {
                return Err("execute como root (sudo infinite-shell helper ...)".into());
            }
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            rust_panels::system::helper_apply(&refs)
        }
        "status" => {
            let uid = unsafe { libc::geteuid() };
            println!("euid={uid} root={}", uid == 0);
            println!("daemon={}", if daemon_alive() { "rodando" } else { "parado" });
            let systemd = std::path::Path::new("/run/systemd/system").exists();
            if systemd {
                let st = Command::new("systemctl").args(["is-active", "infinite-shell.service"]).output();
                println!(
                    "serviço (systemd): {}",
                    st.ok()
                        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                        .unwrap_or_else(|| "desconhecido".into())
                );
            } else if which("rc-service") {
                let st = Command::new("rc-service").args(["infinite-shell", "status"]).output();
                println!(
                    "serviço (openrc): {}",
                    st.ok().map(|o| o.status.success()).unwrap_or(false)
                );
            } else {
                println!("serviço: init não detectado");
            }
            Ok(())
        }
        "backlight" => {
            if unsafe { libc::geteuid() } != 0 {
                return Err("execute como root (sudo infinite-shell helper backlight)".into());
            }
            let rule = "/etc/udev/rules.d/99-infinite-backlight.rules";
            let content = "SUBSYSTEM==\"backlight\", ACTION==\"add\", RUN+=\"/bin/chgrp video /sys%p/brightness\", RUN+=\"/bin/chmod g+w /sys%p/brightness\"\nSUBSYSTEM==\"backlight\", ACTION==\"change\", RUN+=\"/bin/chgrp video /sys%p/brightness\", RUN+=\"/bin/chmod g+w /sys%p/brightness\"\n";
            std::fs::write(rule, content).map_err(|e| format!("{rule}: {e}"))?;
            println!("regra instalada em {rule}");
            let _ = Command::new("udevadm").args(["control", "--reload-rules"]).status();
            let _ = Command::new("udevadm").arg("trigger").status();
            // Apply immediately to existing devices.
            let user = std::env::var("SUDO_USER").unwrap_or_default();
            if let Ok(rd) = std::fs::read_dir("/sys/class/backlight") {
                for e in rd.flatten() {
                    let p = e.path().join("brightness");
                    let _ = Command::new("chgrp").arg("video").arg(&p).status();
                    let _ = Command::new("chmod").arg("g+w").arg(&p).status();
                }
            }
            if !user.is_empty() {
                let _ = Command::new("usermod").args(["-aG", "video", &user]).status();
            }
            println!("brilho liberado para o grupo video; faça logout/login se necessário");
            Ok(())
        }
        "service" => {
            if unsafe { libc::geteuid() } != 0 {
                return Err("execute como root (sudo infinite-shell helper service ...)".into());
            }
            let init = args.get(1).map(String::as_str).unwrap_or("");
            let act = args.get(2).map(String::as_str).unwrap_or("");
            if !["enable", "disable", "start", "stop", "restart", "status"].contains(&act) {
                return Err("ação inválida (enable|disable|start|stop|restart|status)".into());
            }
            match init {
                "systemd" => {
                    let arg = if act == "enable" || act == "disable" {
                        "infinite-shell.service".to_string()
                    } else {
                        arg_for_systemctl(act).to_string()
                    };
                    let mut cmd = Command::new("systemctl");
                    if act == "enable" || act == "disable" {
                        cmd.arg(act).arg(arg);
                    } else {
                        cmd.arg(arg).arg("infinite-shell.service");
                    }
                    let st = cmd.status().map_err(|e| e.to_string())?;
                    if !st.success() {
                        return Err(format!("systemctl falhou ({st})"));
                    }
                }
                "openrc" => {
                    let st = Command::new("rc-service")
                        .args(["infinite-shell", act])
                        .status()
                        .map_err(|e| e.to_string())?;
                    if !st.success() && act != "status" {
                        return Err(format!("rc-service falhou ({st})"));
                    }
                    if act == "enable" {
                        let _ = Command::new("rc-update").args(["add", "infinite-shell", "default"]).status();
                    } else if act == "disable" {
                        let _ = Command::new("rc-update").args(["del", "infinite-shell", "default"]).status();
                    }
                }
                _ => return Err("init inválido (use systemd ou openrc)".into()),
            }
            Ok(())
        }
        other => Err(format!("ação desconhecida: {other}")),
    }
}

fn arg_for_systemctl(act: &str) -> &str {
    match act {
        "start" => "start",
        "stop" => "stop",
        "restart" => "restart",
        _ => "status",
    }
}

fn main() {
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("");

    match cmd {
        "" | "-h" | "--help" | "help" => {
            print_help();
            std::process::exit(0);
        }
        "-V" | "--version" | "version" => {
            println!("infinite-shell {}", version());
            std::process::exit(0);
        }
        "daemon" => {
            if daemon_alive() {
                println!("infinite-shell daemon já está rodando");
                std::process::exit(0);
            }
            match rust_panels::daemon::run() {
                Ok(()) => std::process::exit(0),
                Err(e) => {
                    eprintln!("infinite-shell daemon: {e}");
                    std::process::exit(1);
                }
            }
        }
        "lock" => {
            match shell_core::ipc_send("lock") {
                Ok(r) => done(Ok(r)),
                Err(_) => {
                    shell_core::spawn_lock_screen();
                    std::process::exit(0);
                }
            }
        }
        "lock-now" => {
            // Used by the daemon to avoid spawning through IPC.
            rust_panels::core::spawn_lock_screen();
            std::process::exit(0);
        }
        "launcher" | "app-launcher" => done(toggle_launcher()),
        "picker" | "wallpaper-picker" => done(toggle_picker()),
        "wallpaper" => {
            if args.len() < 2 {
                done(toggle_picker());
            }
            let path = args[1..].join(" ");
            done(ipc(&format!("wallpaper {path}"), true));
        }
        "toggle" | "panel" => {
            if args.get(1).map(|a| a.eq_ignore_ascii_case("launcher")).unwrap_or(false) {
                done(toggle_launcher());
            }
            let cmd = if args.len() > 1 {
                format!("toggle {}", args[1])
            } else if cmd == "panel" {
                "toggle control".to_string()
            } else {
                "toggle".to_string()
            };
            done(ipc(&cmd, true));
        }
        "open" => {
            if args.get(1).map(|a| a.eq_ignore_ascii_case("launcher")).unwrap_or(false) {
                done(open_launcher());
            }
            let cmd = if args.len() > 1 { format!("open {}", args[1]) } else { "open".into() };
            done(ipc(&cmd, true));
        }
        "close" => done(ipc("close", true)),
        "tab" => {
            if args.len() < 2 {
                eprintln!("uso: infinite-shell tab <aba>");
                std::process::exit(1);
            }
            // Validate the tab locally before starting the daemon.
            let name = args[1].to_lowercase();
            if shell_core::tab_index(&name).is_none() {
                eprintln!("infinite-shell: aba inválida: {}", args[1]);
                std::process::exit(1);
            }
            done(ipc(&format!("tab {name}"), true));
        }
        "status" => {
            if !daemon_alive() {
                println!("daemon=parado");
                std::process::exit(1);
            }
            done(ipc("status", false));
        }
        "reload" => done(ipc("reload", true)),
        "quit" | "stop" => done(ipc("quit", false)),
        "notify" => {
            if args.len() < 2 {
                eprintln!("uso: infinite-shell notify <mensagem>");
                std::process::exit(1);
            }
            let msg = args[1..].join(" ");
            done(ipc(&format!("notify {msg}"), true));
        }
        "brightness" => {
            let arg = args.get(1).map(String::as_str).unwrap_or("up");
            done(ipc(&format!("brightness {arg}"), true));
        }
        "volume" => {
            let arg = args.get(1).map(String::as_str).unwrap_or("up");
            done(ipc(&format!("volume {arg}"), true));
        }
        "power" => {
            let mode = args.get(1).map(String::as_str).unwrap_or("");
            if !POWER_MODES.iter().any(|(id, _, _)| *id == mode) {
                let names: Vec<&str> = POWER_MODES.iter().map(|(id, _, _)| *id).collect();
                eprintln!("infinite-shell: modo de energia inválido (use {})", names.join(" | "));
                std::process::exit(1);
            }
            done(ipc(&format!("power {mode}"), true));
        }
        "light" => {
            let mode = args.get(1).map(String::as_str).unwrap_or("");
            if !LIGHT_MODES.iter().any(|(id, _, _)| *id == mode) {
                let names: Vec<&str> = LIGHT_MODES.iter().map(|(id, _, _)| *id).collect();
                eprintln!("infinite-shell: modo leve inválido (use {})", names.join(" | "));
                std::process::exit(1);
            }
            done(ipc(&format!("light {mode}"), true));
        }
        "eq" => {
            let arg = args.get(1).map(String::as_str).unwrap_or("");
            if arg.is_empty() {
                print!("presets: ");
                for (i, p) in EQ_PRESETS.iter().enumerate() {
                    if i > 0 {
                        print!(", ");
                    }
                    print!("{}", p.id);
                }
                println!();
                std::process::exit(0);
            }
            if !["on", "off"].contains(&arg) && !EQ_PRESETS.iter().any(|p| p.id == arg) {
                eprintln!("infinite-shell: preset inválido: {arg}");
                std::process::exit(1);
            }
            done(ipc(&format!("eq {arg}"), true));
        }
        "palette" => {
            let cmd = match args.get(1).map(String::as_str) {
                Some("adaptive") => {
                    let v = args.get(2).map(String::as_str).unwrap_or("on");
                    let on = matches!(v, "on" | "1" | "true" | "sim");
                    format!("palette adaptive {}", if on { "on" } else { "off" })
                }
                Some("apply") | None => "palette".to_string(),
                Some(other) => {
                    eprintln!("uso: infinite-shell palette [adaptive on|off]");
                    eprintln!("argumento desconhecido: {other}");
                    std::process::exit(1);
                }
            };
            done(ipc(&cmd, true));
        }
        "setup" => match cmd_setup() {
            Ok(()) => std::process::exit(0),
            Err(e) => {
                eprintln!("infinite-shell setup: {e}");
                std::process::exit(1);
            }
        },
        "install" => {
            let exe = std::env::current_exe().ok();
            let prog = exe
                .as_ref()
                .and_then(|e| {
                    let p = e.with_file_name("infinite-installer");
                    if p.is_file() { Some(p) } else { None }
                })
                .unwrap_or_else(|| PathBuf::from("infinite-installer"));
            let status = Command::new(&prog).args(&args[1..]).status();
            match status {
                Ok(st) => std::process::exit(st.code().unwrap_or(1)),
                Err(e) => {
                    eprintln!("infinite-shell: não foi possível abrir o instalador: {e}");
                    std::process::exit(1);
                }
            }
        }
        "helper" => match helper(&args[1..]) {
            Ok(()) => std::process::exit(0),
            Err(e) => {
                eprintln!("infinite-shell helper: {e}");
                std::process::exit(1);
            }
        },
        other => {
            eprintln!("infinite-shell: comando desconhecido: {other}");
            eprintln!("use `infinite-shell --help` para ver os comandos");
            std::process::exit(1);
        }
    }
}
