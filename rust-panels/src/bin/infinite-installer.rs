//! Infinite Installer — TUI universal para o Infinite Shell.
//!
//! Detecta distro, gerenciador de pacotes, init, libc, compiladores,
//! compositor e hardware; mostra todo o plano antes de começar; seleciona os
//! apps padrão; instala os ausentes e pede a senha do sudo uma única vez.

#[path = "infinite-installer/catalog.rs"]
mod catalog;
#[path = "infinite-installer/detect.rs"]
mod detect;
#[path = "infinite-installer/exec.rs"]
mod exec;
#[path = "infinite-installer/plan.rs"]
mod plan;
#[path = "infinite-installer/tui.rs"]
mod tui;

use std::collections::HashSet;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::mpsc;

use detect::EnvInfo;
use exec::Progress;
use plan::Selection;

fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn usage() {
    println!(
        "infinite-installer {ver} — instalador do Infinite Shell

USO:
  infinite-installer                     abre a TUI interativa
  infinite-installer --list              lista ambiente, apps e pacotes detectados
  infinite-installer --dry-run           mostra o plano completo sem instalar nada
  infinite-installer --yes               instala sem TUI (usa os padrões ou --apps)
  infinite-installer --apps a,b,c        escolhe apps específicos (ids da lista)
  infinite-installer --no-helper         não instala helper/sudoers
  infinite-installer --no-udev           não instala regra udev de brilho
  infinite-installer --no-service        não configura autostart/integração
  infinite-installer --bin-dir DIR       pasta com os binários a copiar
  infinite-installer --version | --help

Na TUI:
  ↑↓/jk mover · Espaço/Enter marcar · d definir app padrão da categoria
  a marcar tudo · n limpar apps · Tab/←→ trocar etapa · 1/2/3 ir à etapa
  i ir ao resumo · Enter no resumo inicia · q/Esc sai
  A senha do sudo é pedida uma única vez e reutilizada em todas as etapas.",
        ver = version()
    );
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn read_password_tty(prompt: &str) -> Result<String, String> {
    use std::fs::OpenOptions;
    use std::io::Read;
    use std::os::unix::io::AsRawFd;

    if let Ok(mut tty) = OpenOptions::new().read(true).write(true).open("/dev/tty") {
        let fd = tty.as_raw_fd();
        let mut term: libc::termios = unsafe { std::mem::zeroed() };
        let ok = unsafe { libc::tcgetattr(fd, &mut term) } == 0;
        let orig = term;
        if ok {
            term.c_lflag &= !libc::ECHO;
            unsafe {
                libc::tcsetattr(fd, libc::TCSANOW, &term);
            }
        }
        let _ = write!(tty, "{prompt}");
        let _ = tty.flush();
        let mut pw = String::new();
        let mut byte = [0u8; 1];
        loop {
            match tty.read(&mut byte) {
                Ok(0) => break,
                Ok(_) => {
                    if byte[0] == b'\n' || byte[0] == b'\r' {
                        break;
                    }
                    if byte[0] == 0x7f || byte[0] == 0x08 {
                        pw.pop();
                    } else if byte[0] >= 0x20 {
                        pw.push(byte[0] as char);
                    }
                }
                Err(_) => break,
            }
        }
        if ok {
            unsafe {
                libc::tcsetattr(fd, libc::TCSANOW, &orig);
            }
        }
        let _ = writeln!(tty);
        return Ok(pw);
    }
    if unsafe { libc::isatty(0) == 0 } {
        let mut line = String::new();
        let n = std::io::stdin().lock().read_line(&mut line);
        if let Ok(n) = n {
            if n > 0 {
                return Ok(line.trim_end_matches(['\r', '\n']).to_string());
            }
        }
        return Err("não foi possível ler a senha do sudo (sem terminal)".into());
    }
    eprint!("{prompt}");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

fn print_env_full(env: &EnvInfo) {
    println!("Infinite Installer {} — ambiente detectado", version());
    println!("  Distro:      {} (id={} like={} família={})", env.distro_name, env.distro_id, env.distro_like, env.family);
    println!("  Pacotes:     {}", env.pkg.label());
    println!("  Init:        {}", env.init.label());
    println!("  libc:        {}", env.libc);
    println!("  Kernel:      {} / {}", env.kernel, env.arch);
    println!("  CPU:         {}", env.cpu_model);
    println!("  RAM:         {} MB", env.mem_total_mb);
    println!("  GPU:         {}", env.gpu);
    println!("  Bateria:     {} | Brilho: {}", if env.battery { "sim" } else { "não" }, if env.backlight { "sim" } else { "não" });
    println!("  Sessão:      desktop={} compositor={} wayland={}", if env.desktop.is_empty() { "n/d" } else { &env.desktop }, env.compositor, if env.wayland.is_empty() { "n/d" } else { &env.wayland });
    let comps: Vec<String> = env
        .compilers
        .iter()
        .map(|(n, v)| format!("{n} ({v})"))
        .collect();
    println!("  Compiladores: {}", if comps.is_empty() { "nenhum".into() } else { comps.join(", ") });
    if let Some(r) = &env.rust {
        println!("  Rust:        {r}");
    }
    println!("  Usuário:     {} (uid {}, home={}, root={}, sudo={})", env.user, env.uid, env.home.display(), env.is_root, env.has_sudo);
    println!("  Grupo video: {} | sudo: {}", env.video_group, env.sudo_group);
}

fn print_list(env: &EnvInfo) {
    print_env_full(env);
    println!("\nCatálogo de aplicativos:");
    for g in catalog::GROUPS {
        println!("\n── {} — {}", g.title, g.desc);
        for app in catalog::apps_in_group(g.id) {
            let st = if catalog::app_installed(env, app) { "✓" } else { " " };
            let pkg = catalog::package_spec(env, app).unwrap_or_else(|| "—".into());
            println!(
                "  {st} {:<11} {:<18} {:<24} {}{}",
                app.id,
                app.name,
                format!("{}: {}", env.pkg.id(), pkg),
                app.desc,
                if app.default { " [padrão]" } else { "" }
            );
        }
    }
}

struct CliOpts {
    list: bool,
    dry_run: bool,
    yes: bool,
    apps: Option<Vec<String>>,
    no_helper: bool,
    no_udev: bool,
    no_service: bool,
    bin_dir: Option<PathBuf>,
}

fn selection_from_opts(opts: &CliOpts) -> Result<Selection, String> {
    let mut sel = Selection::new();
    if let Some(apps) = &opts.apps {
        let mut set = HashSet::new();
        for id in apps {
            let id = id.trim();
            if id.is_empty() {
                continue;
            }
            let Some(app) = catalog::app_by_id(id) else {
                return Err(format!("app desconhecido: {id}"));
            };
            set.insert(app.id.to_string());
        }
        sel.selected = set;
    }
    if opts.no_helper {
        sel.sys_helper = false;
    }
    if opts.no_udev {
        sel.sys_udev = false;
    }
    if opts.no_service {
        sel.sys_service = false;
    }
    Ok(sel)
}


fn run_plain(env: &EnvInfo, sel: Selection, bin_dir: Option<PathBuf>, dry: bool) -> Result<bool, String> {
    let p = plan::build_plan(env, &sel, bin_dir.as_deref());
    for line in p.summary_lines() {
        println!("{line}");
    }
    if dry {
        return Ok(true);
    }
    if p.needs_sudo && !env.has_sudo && !env.is_root {
        return Err("sudo não encontrado; instale sudo ou execute como root".into());
    }
    let mut password: Option<String> = None;
    if p.needs_sudo && !env.is_root {
        let pw = read_password_tty("Senha do sudo (pedida uma única vez): ")?;
        exec::verify_sudo(&pw)?;
        println!("\nSudo autenticado. Iniciando instalação…\n");
        password = Some(pw);
    }
    let (tx, rx) = mpsc::channel::<Progress>();
    let plan_for_thread = p;
    std::thread::spawn(move || {
        exec::execute(&plan_for_thread, password, bin_dir.as_deref(), tx);
    });
    let mut outcome = None;
    while let Ok(msg) = rx.recv() {
        match msg {
            Progress::Step { index, total, label } => {
                println!("\n[{index}/{total}] {label}");
            }
            Progress::Line(l) => println!("  {l}"),
            Progress::Done(o) => {
                outcome = Some(o);
                break;
            }
        }
    }
    let Some(out) = outcome else {
        return Err("processo de instalação terminou sem resultado".into());
    };
    println!("\nResumo:");
    println!("  Etapas concluídas: {}", out.completed);
    if !out.notes.is_empty() {
        for n in &out.notes {
            println!("  aviso: {n}");
        }
    }
    if out.ok() {
        println!("  ✓ instalação concluída com sucesso");
        Ok(true)
    } else {
        for f in &out.failures {
            println!("  ✗ {f}");
        }
        println!("  instalação terminou com {} falha(s)", out.failures.len());
        Ok(false)
    }
}

fn main() {
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        usage();
        return;
    }
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("infinite-installer {}", version());
        return;
    }
    let mut opts = CliOpts {
        list: args.iter().any(|a| a == "--list"),
        dry_run: args.iter().any(|a| a == "--dry-run"),
        yes: args.iter().any(|a| a == "--yes" || a == "-y"),
        apps: None,
        no_helper: args.iter().any(|a| a == "--no-helper"),
        no_udev: args.iter().any(|a| a == "--no-udev"),
        no_service: args.iter().any(|a| a == "--no-service"),
        bin_dir: None,
    };
    if let Some(v) = arg_value(&args, "--apps") {
        opts.apps = Some(v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect());
    }
    if let Some(v) = arg_value(&args, "--bin-dir") {
        opts.bin_dir = Some(PathBuf::from(v));
    }
    // Validate unknown arguments.
    let known = [
        "--list", "--dry-run", "--yes", "-y", "--no-helper", "--no-udev", "--no-service",
    ];
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--apps" || a == "--bin-dir" {
            if i + 1 >= args.len() {
                eprintln!("infinite-installer: {a} requer um valor");
                std::process::exit(2);
            }
            i += 2;
            continue;
        }
        if !known.contains(&a) {
            eprintln!("infinite-installer: argumento desconhecido: {a}");
            eprintln!("use --help para ver as opções");
            std::process::exit(2);
        }
        i += 1;
    }

    let env = detect::detect();

    if opts.list {
        print_list(&env);
        return;
    }

    if opts.dry_run || opts.yes {
        let sel = match selection_from_opts(&opts) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("infinite-installer: {e}");
                std::process::exit(2);
            }
        };
        match run_plain(&env, sel, opts.bin_dir, opts.dry_run) {
            Ok(true) => std::process::exit(0),
            Ok(false) => std::process::exit(1),
            Err(e) => {
                eprintln!("infinite-installer: {e}");
                std::process::exit(1);
            }
        }
    }

    if !env.is_tty {
        eprintln!("infinite-installer: sem terminal interativo; use --dry-run, --yes ou --list");
        std::process::exit(2);
    }
    // Interactive TUI.
    let bin_dir = opts.bin_dir.clone();
    match tui::run(env, bin_dir) {
        Ok(outcome) => {
            if outcome.ok() {
                std::process::exit(0);
            } else {
                std::process::exit(1);
            }
        }
        Err(e) => {
            eprintln!("infinite-installer: {e}");
            std::process::exit(1);
        }
    }
}
