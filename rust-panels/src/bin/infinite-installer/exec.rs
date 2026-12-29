//! Execution of the installation plan with a single sudo authentication.

use super::detect::InitKind;
use super::plan::{Plan, PkgAction, PkgStep};
use rust_panels::config::{self, Config};
use rust_panels::palette;
use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

#[derive(Debug)]
pub enum Progress {
    Step { index: usize, total: usize, label: String },
    Line(String),
    Done(ExecOutcome),
}

#[derive(Debug, Default)]
pub struct ExecOutcome {
    pub failures: Vec<String>,
    pub notes: Vec<String>,
    pub completed: usize,
}

impl ExecOutcome {
    pub fn ok(&self) -> bool {
        self.failures.is_empty()
    }
}

pub fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-./+:@=,^".contains(c))
    {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub fn verify_sudo(password: &str) -> Result<(), String> {
    let mut child = Command::new("sudo")
        .args(["-S", "-k", "-v", "-p", ""])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("não foi possível executar sudo: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(password.as_bytes());
        let _ = stdin.write_all(b"\n");
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if msg.is_empty() {
            Err("senha do sudo incorreta".into())
        } else {
            let last = msg.lines().last().unwrap_or(&msg).to_string();
            Err(format!("sudo: {last}"))
        }
    }
}

struct StreamCtx<'a> {
    tx: &'a Sender<Progress>,
}

fn spawn_reader<R: std::io::Read + Send + 'static>(
    reader: R,
    tx: Sender<Progress>,
    tail: Arc<Mutex<VecDeque<String>>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let br = BufReader::new(reader);
        for line in br.lines().map_while(Result::ok) {
            let clean = line.trim_end().to_string();
            if clean.len() > 400 {
                let _ = tx.send(Progress::Line(format!("{}…", &clean[..400])));
            } else {
                let _ = tx.send(Progress::Line(clean.clone()));
            }
            if let Ok(mut t) = tail.lock() {
                if t.len() >= 40 {
                    t.pop_front();
                }
                t.push_back(clean);
            }
        }
    })
}

fn run_command(
    mut cmd: Command,
    stdin_prefix: Option<&str>,
    ctx: &StreamCtx<'_>,
) -> Result<(), String> {
    cmd.stdin(if stdin_prefix.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("falha ao iniciar comando: {e}"))?;
    if let Some(prefix) = stdin_prefix {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(prefix.as_bytes());
            let _ = stdin.flush();
        }
    }
    let tail = Arc::new(Mutex::new(VecDeque::new()));
    let t1 = child.stdout.take().map(|s| spawn_reader(s, ctx.tx.clone(), Arc::clone(&tail)));
    let t2 = child.stderr.take().map(|s| spawn_reader(s, ctx.tx.clone(), Arc::clone(&tail)));
    let status = child.wait().map_err(|e| e.to_string())?;
    if let Some(t) = t1 {
        let _ = t.join();
    }
    if let Some(t) = t2 {
        let _ = t.join();
    }
    if status.success() {
        Ok(())
    } else {
        let detail = tail
            .lock()
            .ok()
            .and_then(|t| t.iter().rev().find(|l| !l.trim().is_empty()).cloned())
            .unwrap_or_else(|| format!("código {status}"));
        Err(detail)
    }
}

fn pkg_command(
    step: &PkgStep,
    env: &super::detect::EnvInfo,
    prefix_args: &[String],
    packages: &[String],
    use_sudo: bool,
    password: Option<&str>,
) -> Command {
    let mut cmd = Command::new(step.program.as_str());
    if use_sudo && step.sudo && !env.is_root {
        // Re-exec via sudo, preserving explicit env vars using `env`.
        let mut sudo = Command::new("sudo");
        sudo.args(["-S", "-k", "-p", ""]);
        if !step.env.is_empty() {
            sudo.arg("env");
            for (k, v) in &step.env {
                sudo.arg(format!("{k}={v}"));
            }
        }
        sudo.arg(&step.program);
        sudo.args(prefix_args);
        sudo.args(packages);
        let _ = password;
        return sudo;
    }
    for (k, v) in &step.env {
        cmd.env(k, v);
    }
    cmd.args(prefix_args);
    cmd.args(packages);
    cmd
}

fn run_pkg_step(
    step: &PkgStep,
    env: &super::detect::EnvInfo,
    password: Option<&str>,
    ctx: &StreamCtx<'_>,
    outcome: &mut ExecOutcome,
) -> bool {
    let _ = password;
    let prefix_len = step.args.len().saturating_sub(step.packages.len());
    let prefix = &step.args[..prefix_len];
    let packages = &step.args[prefix_len..];
    let cmd = pkg_command(step, env, prefix, packages, true, password);
    // stdin gets the passwords separated by newline for sudo; when not sudo,
    // stdin is ignored by managers anyway.
    let stdin = password.map(|p| format!("{p}\n"));
    match run_command(cmd, stdin.as_deref(), ctx) {
        Ok(()) => {
            let _ = ctx.tx.send(Progress::Line(format!("✓ {}", step.label)));
            true
        }
        Err(e) => {
            if step.action == PkgAction::Install && step.packages.len() > 1 {
                let _ = ctx.tx.send(Progress::Line(format!(
                    "! {} falhou ({}); tentando pacote por pacote…",
                    step.label, e
                )));
                let mut any_fail = false;
                for (i, pkg) in packages.iter().enumerate() {
                    let _ = i;
                    let cmd = pkg_command(step, env, prefix, std::slice::from_ref(pkg), true, password);
                    // `pkg_command` adds env via `env` / cmd.env, good.
                    let res = run_command(cmd, stdin.as_deref(), ctx);
                    match res {
                        Ok(()) => {
                            let _ = ctx.tx.send(Progress::Line(format!("✓ instalado: {pkg}")));
                        }
                        Err(err) => {
                            any_fail = true;
                            outcome.failures.push(format!(
                                "{}: pacote {} falhou: {}",
                                step.label, pkg, err
                            ));
                        }
                    }
                }
                if any_fail {
                    false
                } else {
                    true
                }
            } else {
                outcome
                    .failures
                    .push(format!("{}: {}", step.label, e));
                let _ = ctx.tx.send(Progress::Line(format!("✗ {}: {}", step.label, e)));
                false
            }
        }
    }
}

fn privileged_script(plan: &Plan) -> Option<String> {
    if !plan.sys_helper && !plan.sys_udev {
        return None;
    }
    let mut s = String::from("set -e\n");
    let user = plan.env.user.as_str();
    if plan.sys_helper {
        if let Some(src) = plan.helper_src.as_ref() {
            let srcq = shell_quote(&src.display().to_string());
            s.push_str(&format!(
                r#"# Infinite Shell: helper privilegiado
mkdir -p /usr/local/lib/infinite-shell
if [ "$(readlink -f {srcq})" != "$(readlink -f /usr/local/lib/infinite-shell/infinite-shell 2>/dev/null || true)" ]; then
  install -m 0755 {srcq} /usr/local/lib/infinite-shell/infinite-shell
fi
cat > /usr/local/lib/infinite-shell/helper <<'INFINITE_HELPER_EOF'
#!/bin/sh
exec /usr/local/lib/infinite-shell/infinite-shell helper "$@"
INFINITE_HELPER_EOF
chmod 0755 /usr/local/lib/infinite-shell/helper
TARGET_USER={userq}
if [ -n "$TARGET_USER" ]; then
  mkdir -p /etc/sudoers.d
  tmp=$(mktemp /etc/sudoers.d/.infinite-shell.XXXXXX)
  printf '%s ALL=(root) NOPASSWD: /usr/local/lib/infinite-shell/helper\n' "$TARGET_USER" > "$tmp"
  chmod 0440 "$tmp"
  if command -v visudo >/dev/null 2>&1; then visudo -cf "$tmp" >/dev/null; fi
  mv "$tmp" /etc/sudoers.d/infinite-shell
  chmod 0440 /etc/sudoers.d/infinite-shell
fi
"#,
                srcq = srcq,
                userq = shell_quote(user)
            ));
        }
    }
    if plan.sys_udev {
        s.push_str(&format!(
            r#"# Infinite Shell: brilho sem root
mkdir -p /etc/udev/rules.d
cat > /etc/udev/rules.d/99-infinite-backlight.rules <<'INFINITE_UDEV_EOF'
SUBSYSTEM=="backlight", ACTION=="add", RUN+="/bin/chgrp video /sys%p/brightness", RUN+="/bin/chmod g+w /sys%p/brightness"
SUBSYSTEM=="backlight", ACTION=="change", RUN+="/bin/chgrp video /sys%p/brightness", RUN+="/bin/chmod g+w /sys%p/brightness"
INFINITE_UDEV_EOF
if command -v udevadm >/dev/null 2>&1; then
  udevadm control --reload-rules >/dev/null 2>&1 || true
  udevadm trigger --subsystem-match=backlight >/dev/null 2>&1 || true
fi
if [ -d /sys/class/backlight ]; then
  for b in /sys/class/backlight/*/brightness; do
    [ -e "$b" ] || continue
    chgrp video "$b" 2>/dev/null || true
    chmod g+w "$b" 2>/dev/null || true
  done
fi
TARGET_USER={userq}
if [ -n "$TARGET_USER" ] && getent group video >/dev/null 2>&1; then
  if command -v usermod >/dev/null 2>&1; then
    usermod -aG video "$TARGET_USER" >/dev/null 2>&1 || true
  elif command -v addgroup >/dev/null 2>&1; then
    addgroup "$TARGET_USER" video >/dev/null 2>&1 || true
  fi
fi
"#,
            userq = shell_quote(user)
        ));
    }
    Some(s)
}

fn config_step(plan: &Plan, tx: &Sender<Progress>) -> Result<(), String> {
    let mut cfg = Config::load();
    if let Some(term) = &plan.terminal_cmd {
        if !term.is_empty() {
            cfg.launcher.terminal = term.clone();
        }
    }
    cfg.sanitize();
    cfg.save();
    palette::ensure_setup();
    palette::sync_matugen_config(&cfg);
    let _ = rust_panels::wallpaper::ensure_script();
    let dir = config::config_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let defaults = dir.join("defaults.conf");
    fs::write(&defaults, &plan.defaults_text)
        .map_err(|e| format!("{}: {e}", defaults.display()))?;
    let wp_dir = config::wallpaper_dir(&cfg);
    let _ = fs::create_dir_all(&wp_dir);
    let _ = tx.send(Progress::Line(format!(
        "✓ configuração salva em {}",
        config::config_path().display()
    )));
    let _ = tx.send(Progress::Line(format!(
        "✓ preferências padrão em {}",
        defaults.display()
    )));
    let _ = tx.send(Progress::Line(format!(
        "✓ pasta de wallpapers: {}",
        wp_dir.display()
    )));
    Ok(())
}

fn copy_bins_step(plan: &Plan, tx: &Sender<Progress>) -> Result<(), Vec<String>> {
    let mut failures = Vec::new();
    if let Some(parent) = plan.copy_bins.first().and_then(|(_, d)| d.parent()) {
        if let Err(e) = fs::create_dir_all(parent) {
            failures.push(format!("criar {}: {e}", parent.display()));
            return Err(failures);
        }
    }
    for (src, dst) in &plan.copy_bins {
        let tmp = dst.with_extension("new");
        let res = fs::copy(src, &tmp)
            .and_then(|_| fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755)))
            .and_then(|_| fs::rename(&tmp, dst));
        match res {
            Ok(()) => {
                let _ = tx.send(Progress::Line(format!(
                    "✓ {} → {}",
                    src.display(),
                    dst.display()
                )));
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                failures.push(format!("copiar {}: {e}", src.display()));
                let _ = tx.send(Progress::Line(format!("✗ copiar {}: {e}", src.display())));
            }
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures)
    }
}

fn user_integration(plan: &Plan, tx: &Sender<Progress>, outcome: &mut ExecOutcome) {
    let home = &plan.env.home;
    let bin = home.join(".local/bin/infinite-shell");
    let bin_str = bin.display().to_string();

    // XDG autostart (works for most desktop sessions).
    let autostart_dir = home.join(".config/autostart");
    if fs::create_dir_all(&autostart_dir).is_ok() {
        let exec = if bin_str.contains(' ') {
            format!("\"{}\" daemon", bin_str.replace('"', "\\\""))
        } else {
            format!("{bin_str} daemon")
        };
        let desktop = format!(
            "[Desktop Entry]\nType=Application\nName=Infinite Shell\nComment=Barra, dock, painéis e lockscreen\nExec={exec}\nTryExec={bin_str}\nTerminal=false\nX-GNOME-Autostart-enabled=true\nNoDisplay=true\n"
        );
        let p = autostart_dir.join("infinite-shell.desktop");
        match fs::write(&p, desktop) {
            Ok(()) => {
                let _ = tx.send(Progress::Line(format!("✓ autostart XDG: {}", p.display())));
            }
            Err(e) => outcome
                .notes
                .push(format!("autostart XDG não gravado: {e}")),
        }
    }

    // Mango config integration (idempotent, keeps a backup).  Legacy bar
    // launchers are commented out so the new shell does not duplicate them.
    let mango = home.join(".config/mango/config.conf");
    if mango.is_file() {
        if let Ok(text) = fs::read_to_string(&mango) {
            if !text.contains("infinite-shell daemon") {
                let backup = mango.with_extension("conf.pre-infinite-shell");
                let _ = fs::copy(&mango, &backup);
                let mut new_text = String::new();
                let mut replaced = Vec::new();
                for line in text.lines() {
                    let t = line.trim_start();
                    let legacy_bar = t.starts_with("exec_once=waybar")
                        || (t.starts_with("exec_once=")
                            && (t.contains("/control-panel")
                                || t.contains("control-panel ")
                                || t.trim_end() == "exec_once=control-panel")
                            && !t.contains("qs "));
                    if legacy_bar {
                        if !line.trim_start().starts_with('#') {
                            replaced.push(line.trim().to_string());
                        }
                        new_text.push_str(&format!("# [infinite-shell] {line}\n"));
                    } else {
                        new_text.push_str(line);
                        new_text.push('\n');
                    }
                }
                if !new_text.ends_with('\n') {
                    new_text.push('\n');
                }
                new_text.push_str(&format!(
                    "\n# Infinite Shell: barra, dock, moldura e painéis\nexec_once={bin_str} daemon\n"
                ));
                match fs::write(&mango, new_text) {
                    Ok(()) => {
                        let _ = tx.send(Progress::Line(format!(
                            "✓ integração Mango (backup em {})",
                            backup.display()
                        )));
                        if !replaced.is_empty() {
                            let _ = tx.send(Progress::Line(format!(
                                "✓ barra antiga desativada: {}",
                                replaced.join(", ")
                            )));
                        }
                    }
                    Err(e) => outcome
                        .notes
                        .push(format!("não foi possível editar {}: {e}", mango.display())),
                }
            } else {
                let _ = tx.send(Progress::Line(
                    "✓ Mango já inicia o Infinite Shell".into(),
                ));
            }
        }
    }

    // systemd user unit (enabled if a user manager is available).
    if plan.env.init == InitKind::Systemd {
        let unit_dir = home.join(".config/systemd/user");
        if fs::create_dir_all(&unit_dir).is_ok() {
            let unit = format!(
                "[Unit]\nDescription=Infinite Shell\nPartOf=graphical-session.target\nAfter=graphical-session.target\n\n[Service]\nExecStart={bin_str} daemon\nRestart=on-failure\nRestartSec=1\n\n[Install]\nWantedBy=graphical-session.target\n"
            );
            let p = unit_dir.join("infinite-shell.service");
            match fs::write(&p, unit) {
                Ok(()) => {
                    let _ = tx.send(Progress::Line(format!(
                        "✓ unidade systemd --user: {}",
                        p.display()
                    )));
                    let reload = Command::new("systemctl")
                        .args(["--user", "daemon-reload"])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                    if reload.map(|s| s.success()).unwrap_or(false) {
                        let enable = Command::new("systemctl")
                            .args(["--user", "enable", "infinite-shell.service"])
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .status();
                        if enable.map(|s| s.success()).unwrap_or(false) {
                            let _ = tx.send(Progress::Line(
                                "✓ serviço systemd --user habilitado".into(),
                            ));
                        } else {
                            outcome.notes.push(
                                "unidade systemd criada, mas não foi possível habilitá-la agora"
                                    .into(),
                            );
                        }
                    }
                }
                Err(e) => outcome
                    .notes
                    .push(format!("unidade systemd não gravada: {e}")),
            }
        }
    }
}

fn reload_running_daemon() {
    if let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR") {
        let sock = Path::new(&runtime).join("infinite-shell.sock");
        if let Ok(mut s) = std::os::unix::net::UnixStream::connect(sock) {
            let _ = s.write_all(b"reload\n");
            let _ = s.flush();
        }
    }
}

pub fn execute(
    plan: &Plan,
    password: Option<String>,
    bin_dir: Option<&Path>,
    tx: Sender<Progress>,
) {
    let _ = bin_dir;
    let mut outcome = ExecOutcome::default();
    let priv_script = privileged_script(plan);
    let total = 1
        + usize::from(!plan.copy_bins.is_empty())
        + plan.pkg_steps.len()
        + usize::from(priv_script.is_some())
        + usize::from(plan.sys_service);
    let mut index = 0usize;

    let ctx = StreamCtx { tx: &tx };

    // 1. Config.
    index += 1;
    let _ = tx.send(Progress::Step {
        index,
        total,
        label: "Salvando configuração e integração Matugen".into(),
    });
    if let Err(e) = config_step(plan, &tx) {
        outcome.failures.push(format!("configuração: {e}"));
        let _ = tx.send(Progress::Line(format!("✗ configuração: {e}")));
    } else {
        outcome.completed += 1;
    }

    // 2. Copy binaries.
    if !plan.copy_bins.is_empty() {
        index += 1;
        let _ = tx.send(Progress::Step {
            index,
            total,
            label: "Copiando binários para ~/.local/bin".into(),
        });
        match copy_bins_step(plan, &tx) {
            Ok(()) => outcome.completed += 1,
            Err(errs) => outcome.failures.extend(errs),
        }
    } else if !plan.missing_bins.is_empty() {
        outcome.notes.push(format!(
            "binários ausentes para copiar: {}",
            plan.missing_bins.join(", ")
        ));
    }

    // 3. Package manager steps.
    for step in &plan.pkg_steps {
        index += 1;
        let _ = tx.send(Progress::Step {
            index,
            total,
            label: step.label.clone(),
        });
        if run_pkg_step(
            step,
            &plan.env,
            password.as_deref(),
            &ctx,
            &mut outcome,
        ) {
            outcome.completed += 1;
        }
    }

    // 4. Privileged helper/udev script (single sudo invocation).
    if let Some(script) = priv_script {
        index += 1;
        let label = match (plan.sys_helper, plan.sys_udev) {
            (true, true) => "Instalando helper, sudoers e regra de brilho (uma única vez)",
            (true, false) => "Instalando helper privilegiado e sudoers",
            (false, true) => "Instalando regra udev de brilho",
            _ => "Ações de sistema",
        };
        let _ = tx.send(Progress::Step {
            index,
            total,
            label: label.into(),
        });
        // The script is kept in a private temporary file so the password on
        // stdin is never interpreted as shell code (even with NOPASSWD sudo).
        let tmp_script = std::env::temp_dir().join(format!(
            "infinite-installer-{}.sh",
            std::process::id()
        ));
        let script_res = fs::write(&tmp_script, &script).map(|_| {
            let _ = fs::set_permissions(&tmp_script, fs::Permissions::from_mode(0o600));
        });
        let cmd = if plan.env.is_root {
            let mut c = Command::new("sh");
            c.arg(&tmp_script);
            c
        } else {
            let mut c = Command::new("sudo");
            c.args(["-S", "-k", "-p", "", "sh"]).arg(&tmp_script);
            c
        };
        let stdin_payload = if plan.env.is_root {
            None
        } else {
            Some(format!("{}\n", password.clone().unwrap_or_default()))
        };
        let result = match script_res {
            Ok(()) => run_command(cmd, stdin_payload.as_deref(), &ctx),
            Err(e) => Err(format!("não foi possível criar script temporário: {e}")),
        };
        let _ = fs::remove_file(&tmp_script);
        match result {
            Ok(()) => {
                let _ = tx.send(Progress::Line(format!("✓ {}", label)));
                outcome.completed += 1;
                if plan.sys_udev {
                    outcome
                        .notes
                        .push("grupo video atualizado; faça logout/login para o brilho funcionar sem root".into());
                }
            }
            Err(e) => {
                outcome
                    .failures
                    .push(format!("{label}: {e}"));
                let _ = tx.send(Progress::Line(format!("✗ {}: {}", label, e)));
            }
        }
    }

    // 5. User integration (autostart, Mango, systemd --user).
    if plan.sys_service {
        index += 1;
        let _ = tx.send(Progress::Step {
            index,
            total,
            label: "Configurando autostart e integração com o compositor".into(),
        });
        user_integration(plan, &tx, &mut outcome);
        outcome.completed += 1;
    }

    reload_running_daemon();
    let _ = tx.send(Progress::Done(outcome));
}
