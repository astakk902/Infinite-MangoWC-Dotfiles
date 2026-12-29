//! Environment detection for the Infinite Shell installer.
//!
//! Everything here is read-only and avoids external crates: distro files,
//! `/proc`, `ldconfig` and `--version` probes with tiny timeouts.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackageManager {
    Pacman { aur: Option<String> },
    Apt,
    Dnf,
    Zypper,
    Apk,
    Xbps,
    Emerge,
    Eopkg,
    Nix,
    Unknown,
}

impl PackageManager {
    pub fn id(&self) -> &'static str {
        match self {
            PackageManager::Pacman { .. } => "pacman",
            PackageManager::Apt => "apt",
            PackageManager::Dnf => "dnf",
            PackageManager::Zypper => "zypper",
            PackageManager::Apk => "apk",
            PackageManager::Xbps => "xbps",
            PackageManager::Emerge => "emerge",
            PackageManager::Eopkg => "eopkg",
            PackageManager::Nix => "nix",
            PackageManager::Unknown => "desconhecido",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            PackageManager::Pacman { aur: Some(_) } => "pacman + AUR helper",
            PackageManager::Pacman { aur: None } => "pacman",
            PackageManager::Apt => "apt-get",
            PackageManager::Dnf => "dnf",
            PackageManager::Zypper => "zypper",
            PackageManager::Apk => "apk",
            PackageManager::Xbps => "xbps",
            PackageManager::Emerge => "emerge",
            PackageManager::Eopkg => "eopkg",
            PackageManager::Nix => "nix",
            PackageManager::Unknown => "não detectado",
        }
    }

    pub fn known(&self) -> bool {
        !matches!(self, PackageManager::Unknown)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InitKind {
    Systemd,
    OpenRc,
    Runit,
    S6,
    Dinit,
    SysV,
    Unknown,
}

impl InitKind {
    pub fn label(&self) -> &'static str {
        match self {
            InitKind::Systemd => "systemd",
            InitKind::OpenRc => "OpenRC",
            InitKind::Runit => "runit",
            InitKind::S6 => "s6",
            InitKind::Dinit => "dinit",
            InitKind::SysV => "SysVinit",
            InitKind::Unknown => "desconhecido",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct EnvInfo {
    pub distro_name: String,
    pub distro_id: String,
    pub distro_like: String,
    pub family: String,
    pub pkg: PackageManager,
    pub init: InitKind,
    pub libc: String,
    pub compilers: Vec<(String, String)>,
    pub rust: Option<String>,
    pub kernel: String,
    pub arch: String,
    pub cpu_model: String,
    pub mem_total_mb: u64,
    pub gpu: String,
    pub battery: bool,
    pub backlight: bool,
    pub wayland: String,
    pub desktop: String,
    pub compositor: String,
    pub user: String,
    pub uid: u32,
    pub home: PathBuf,
    pub is_root: bool,
    pub has_sudo: bool,
    pub is_tty: bool,
    pub libs: HashSet<String>,
    pub video_group: bool,
    pub sudo_group: bool,
}

impl Default for PackageManager {
    fn default() -> Self {
        PackageManager::Unknown
    }
}

impl Default for InitKind {
    fn default() -> Self {
        InitKind::Unknown
    }
}

pub fn which(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let p = PathBuf::from(name);
        return p.is_file().then_some(p);
    }
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let p = dir.join(name);
        if is_executable(&p) {
            return Some(p);
        }
    }
    None
}

fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .map(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
        .unwrap_or(false)
}

pub fn command_with_timeout(mut cmd: Command, secs: u64) -> Option<String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().ok()?;
    let (tx, rx) = mpsc::channel();
    let mut stdout = child.stdout.take();
    thread::spawn(move || {
        use std::io::Read;
        let mut buf = String::new();
        if let Some(s) = stdout.as_mut() {
            let _ = s.read_to_string(&mut buf);
        }
        let _ = tx.send(buf);
    });
    match rx.recv_timeout(Duration::from_secs(secs)) {
        Ok(s) => {
            let _ = child.wait();
            Some(s)
        }
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            None
        }
    }
}

fn read_trim(path: &str) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn parse_os_release() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for path in ["/etc/os-release", "/usr/lib/os-release"] {
        if let Ok(text) = fs::read_to_string(path) {
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = line.split_once('=') {
                    let v = v
                        .trim()
                        .trim_matches('"')
                        .trim_matches('\'')
                        .to_string();
                    out.push((k.trim().to_string(), v));
                }
            }
            break;
        }
    }
    out
}

fn os_value(kv: &[(String, String)], key: &str) -> String {
    kv.iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

fn detect_pkg_manager(distro_id: &str, family: &str) -> PackageManager {
    // Prefer the package manager matching the distro family; fall back to
    // whichever known binary exists.
    let order: &[&str] = match family {
        "debian" => &["apt", "dnf", "zypper", "pacman", "apk", "xbps", "emerge", "eopkg", "nix"],
        "arch" => &["pacman", "apk", "apt", "dnf", "zypper", "xbps", "emerge", "eopkg", "nix"],
        "fedora" => &["dnf", "yum", "zypper", "apt", "pacman", "apk", "xbps", "emerge", "nix"],
        "suse" => &["zypper", "dnf", "apt", "pacman", "apk", "xbps", "emerge", "nix"],
        "alpine" => &["apk", "apt", "dnf", "pacman", "xbps", "emerge", "nix"],
        "void" => &["xbps", "apt", "dnf", "pacman", "apk", "emerge", "nix"],
        "gentoo" => &["emerge", "apt", "dnf", "pacman", "apk", "xbps", "nix"],
        "solus" => &["eopkg", "apt", "dnf", "pacman", "apk", "xbps", "emerge", "nix"],
        "nixos" => &["nix", "apt", "dnf", "pacman", "apk", "xbps", "emerge"],
        _ => &["pacman", "apt", "dnf", "zypper", "apk", "xbps", "emerge", "eopkg", "nix"],
    };
    let _ = distro_id;
    let mut found = PackageManager::Unknown;
    for cand in order {
        let ok = match *cand {
            "apt" => which("apt-get").is_some(),
            "dnf" => which("dnf").is_some() || which("yum").is_some(),
            other => which(other).is_some(),
        };
        if !ok {
            continue;
        }
        found = match *cand {
            "pacman" => {
                let aur = which("paru")
                    .map(|_| "paru".to_string())
                    .or_else(|| which("yay").map(|_| "yay".to_string()));
                PackageManager::Pacman { aur }
            }
            "apt" => PackageManager::Apt,
            "dnf" => PackageManager::Dnf,
            "zypper" => PackageManager::Zypper,
            "apk" => PackageManager::Apk,
            "xbps" => PackageManager::Xbps,
            "emerge" => PackageManager::Emerge,
            "eopkg" => PackageManager::Eopkg,
            "nix" => PackageManager::Nix,
            _ => PackageManager::Unknown,
        };
        break;
    }
    found
}

fn detect_family(id: &str, like: &str) -> String {
    let all = format!("{} {}", id, like).to_lowercase();
    let has = |s: &str| all.split_whitespace().any(|w| w == s);
    if has("debian") || has("ubuntu") {
        "debian".into()
    } else if has("arch") || has("manjaro") || has("artix") || has("endeavouros") {
        "arch".into()
    } else if has("fedora") || has("rhel") || has("centos") || has("nobara") {
        "fedora".into()
    } else if has("suse") || has("opensuse") || has("sles") {
        "suse".into()
    } else if has("alpine") {
        "alpine".into()
    } else if has("void") {
        "void".into()
    } else if has("gentoo") || has("funtoo") {
        "gentoo".into()
    } else if has("solus") {
        "solus".into()
    } else if has("nixos") || has("nix") {
        "nixos".into()
    } else {
        "desconhecida".into()
    }
}

fn detect_init() -> InitKind {
    let comm = read_trim("/proc/1/comm");
    let cmdline = fs::read_to_string("/proc/1/cmdline")
        .unwrap_or_default()
        .replace('\0', " ");
    let pid1 = fs::read_link("/proc/1/exe")
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .unwrap_or_default();
    let all = format!("{comm} {pid1} {cmdline}").to_lowercase();
    if all.contains("systemd") || (Path::new("/run/systemd/system").exists() && which("systemctl").is_some()) {
        InitKind::Systemd
    } else if all.contains("openrc-init") {
        InitKind::OpenRc
    } else if all.contains("runit") || Path::new("/run/runit").exists() || (which("runsvdir").is_some() && which("sv").is_some()) {
        InitKind::Runit
    } else if all.contains("s6") || Path::new("/run/s6").exists() {
        InitKind::S6
    } else if all.contains("dinit") || which("dinitctl").is_some() {
        InitKind::Dinit
    } else if all.contains("init") || Path::new("/etc/init.d").is_dir() {
        InitKind::SysV
    } else if which("rc-service").is_some() && which("openrc").is_some() {
        InitKind::OpenRc
    } else {
        InitKind::Unknown
    }
}

fn detect_libc() -> String {
    if let Ok(rd) = fs::read_dir("/lib") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("ld-musl-") {
                let target = fs::read_link(e.path())
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                    .unwrap_or_default();
                let ver = target
                    .split("libc.musl-")
                    .nth(1)
                    .map(|s| format!(" {s}"))
                    .unwrap_or_default();
                return format!("musl{ver}");
            }
        }
    }
    let mut cmd = Command::new("getconf");
    cmd.arg("GNU_LIBC_VERSION");
    if let Some(out) = command_with_timeout(cmd, 2) {
        let t = out.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }
    let mut cmd = Command::new("ldd");
    cmd.arg("--version");
    if let Some(out) = command_with_timeout(cmd, 2) {
        let first = out.lines().next().unwrap_or("").trim().to_string();
        if first.to_lowercase().contains("musl") {
            return first;
        }
        if first.to_lowercase().contains("glibc") || first.to_lowercase().contains("gnu libc") {
            return first;
        }
        if first.to_lowercase().contains("uclibc") {
            return first;
        }
    }
    if Path::new("/system/bin/linker64").exists() {
        return "bionic (Android/Termux)".into();
    }
    "desconhecida".into()
}

fn probe_compilers() -> (Vec<(String, String)>, Option<String>) {
    let mut out = Vec::new();
    for (name, args) in [
        ("gcc", vec!["--version"]),
        ("clang", vec!["--version"]),
        ("cc", vec!["--version"]),
        ("musl-gcc", vec!["--version"]),
        ("tcc", vec!["-v"]),
    ] {
        if which(name).is_none() {
            continue;
        }
        let mut cmd = Command::new(name);
        cmd.args(&args);
        let ver = command_with_timeout(cmd, 2)
            .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
            .unwrap_or_default();
        // Skip duplicate `cc` if it is the same version string as gcc.
        if name == "cc" && out.iter().any(|(_, v)| v == &ver) {
            continue;
        }
        if out.iter().any(|(n, _)| n == name) {
            continue;
        }
        out.push((name.to_string(), ver));
    }
    let rust = if which("rustc").is_some() {
        let mut cmd = Command::new("rustc");
        cmd.arg("--version");
        command_with_timeout(cmd, 2).map(|s| s.trim().to_string())
    } else {
        None
    };
    (out, rust)
}

fn parse_mem_total() -> u64 {
    fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|t| {
            t.lines()
                .find(|l| l.starts_with("MemTotal:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse::<u64>().ok())
        })
        .map(|kb| kb / 1024)
        .unwrap_or(0)
}

fn detect_gpu() -> String {
    let mut names = Vec::new();
    if let Ok(rd) = fs::read_dir("/sys/class/drm") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !name.starts_with("card") || name.contains('-') {
                continue;
            }
            let uevent = e.path().join("device/uevent");
            if let Ok(text) = fs::read_to_string(&uevent) {
                let driver = text
                    .lines()
                    .find(|l| l.starts_with("DRIVER="))
                    .map(|l| l.trim_start_matches("DRIVER=").to_string());
                let pci = text
                    .lines()
                    .find(|l| l.starts_with("PCI_ID="))
                    .map(|l| l.trim_start_matches("PCI_ID=").to_string());
                if let Some(d) = driver {
                    let s = match pci {
                        Some(p) => format!("{d} ({p})"),
                        None => d,
                    };
                    if !names.contains(&s) {
                        names.push(s);
                    }
                }
            }
        }
    }
    if names.is_empty() {
        "não detectada".into()
    } else {
        names.join(", ")
    }
}

fn detect_compositor() -> String {
    let env = std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_lowercase();
    if !env.is_empty() && env != "generic" {
        // Prefer a concrete process match below, fall back to env later.
    }
    let known = [
        "mango", "Hyprland", "sway", "niri", "river", "labwc", "weston", "kwin_wayland",
        "gnome-shell", "cosmic-comp", "cage", "dwl", "wayfire", "qtile", "awesome",
        "i3", "openbox", "xfwm4", "mutter",
    ];
    let mut found: Vec<String> = Vec::new();
    if let Ok(rd) = fs::read_dir("/proc") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !name.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if let Ok(comm) = fs::read_to_string(e.path().join("comm")) {
                let comm = comm.trim();
                if let Some(k) = known.iter().find(|k| k.eq_ignore_ascii_case(comm)) {
                    let s = (*k).to_string();
                    if !found.contains(&s) {
                        found.push(s);
                    }
                }
            }
        }
    }
    let from_env = |v: &str| v.split(':').find(|s| !s.is_empty()).map(|s| s.to_string());
    if !found.is_empty() {
        found.join(", ")
    } else if let Some(e) = from_env(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default()) {
        e
    } else if let Some(e) = from_env(&std::env::var("DESKTOP_SESSION").unwrap_or_default()) {
        e
    } else {
        "não detectado".into()
    }
}

fn parse_ldconfig() -> HashSet<String> {
    let mut libs = HashSet::new();
    let mut cmd = Command::new("ldconfig");
    cmd.arg("-p");
    if let Some(out) = command_with_timeout(cmd, 3) {
        for line in out.lines() {
            if let Some((_, path)) = line.split_once("=> ") {
                if let Some(name) = Path::new(path.trim()).file_name() {
                    libs.insert(name.to_string_lossy().to_string());
                }
            }
        }
    }
    libs
}

fn group_exists(group: &str) -> bool {
    fs::read_to_string("/etc/group")
        .map(|t| t.lines().any(|l| l.split(':').next() == Some(group)))
        .unwrap_or(false)
}


pub fn detect() -> EnvInfo {
    let kv = parse_os_release();
    let distro_name = {
        let pretty = os_value(&kv, "PRETTY_NAME");
        if pretty.is_empty() {
            os_value(&kv, "NAME")
        } else {
            pretty
        }
    };
    let distro_id = os_value(&kv, "ID").to_lowercase();
    let distro_like = os_value(&kv, "ID_LIKE").to_lowercase();
    let family = detect_family(&distro_id, &distro_like);
    let pkg = detect_pkg_manager(&distro_id, &family);
    let (compilers, rust) = probe_compilers();
    let user = std::env::var("USER").unwrap_or_else(|_| {
        fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|t| {
                t.lines()
                    .find(|l| l.starts_with("Uid:"))
                    .and_then(|l| l.split_whitespace().nth(1))
                    .map(|uid| {
                        fs::read_to_string("/etc/passwd")
                            .ok()
                            .and_then(|p| {
                                p.lines().find_map(|line| {
                                    let f: Vec<&str> = line.split(':').collect();
                                    (f.get(2) == Some(&uid)).then(|| f[0].to_string())
                                })
                            })
                            .unwrap_or_else(|| uid.to_string())
                    })
            })
            .unwrap_or_else(|| "user".into())
    });
    let uid = unsafe { libc::getuid() };
    let home = PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into()));
    let backlight = fs::read_dir("/sys/class/backlight")
        .map(|mut rd| rd.next().is_some())
        .unwrap_or(false);
    let battery = fs::read_dir("/sys/class/power_supply")
        .map(|rd| {
            rd.flatten().any(|e| {
                fs::read_to_string(e.path().join("type"))
                    .map(|t| t.trim().eq_ignore_ascii_case("Battery"))
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false);
    let cpu_model = fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|t| {
            t.lines()
                .find(|l| l.to_lowercase().starts_with("model name"))
                .and_then(|l| l.split_once(':'))
                .map(|(_, v)| v.trim().to_string())
        })
        .unwrap_or_else(|| "desconhecida".into());
    let kernel = read_trim("/proc/sys/kernel/osrelease");
    let arch = std::env::consts::ARCH.to_string();
    let wayland = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    let desktop = std::env::var("XDG_CURRENT_DESKTOP")
        .or_else(|_| std::env::var("XDG_SESSION_DESKTOP"))
        .unwrap_or_default();
    let is_root = unsafe { libc::geteuid() } == 0;
    let has_sudo = is_root || which("sudo").is_some();
    let is_tty = unsafe { libc::isatty(0) == 1 } && unsafe { libc::isatty(1) == 1 };
    EnvInfo {
        distro_name,
        distro_id,
        distro_like,
        family,
        pkg,
        init: detect_init(),
        libc: detect_libc(),
        compilers,
        rust,
        kernel,
        arch,
        cpu_model,
        mem_total_mb: parse_mem_total(),
        gpu: detect_gpu(),
        battery,
        backlight,
        wayland,
        desktop,
        compositor: detect_compositor(),
        user,
        uid,
        home,
        is_root,
        has_sudo,
        is_tty,
        libs: parse_ldconfig(),
        video_group: group_exists("video"),
        sudo_group: group_exists("sudo"),
    }
}

pub fn is_installed(env: &EnvInfo, check: &str) -> bool {
    if let Some(lib) = check.strip_prefix("lib:") {
        return env.libs.contains(lib);
    }
    if let Some(path) = check.strip_prefix("path:") {
        let expanded = if let Some(rest) = path.strip_prefix("~/") {
            env.home.join(rest)
        } else {
            PathBuf::from(path)
        };
        return expanded.is_file();
    }
    if let Some(cmd) = check.strip_prefix("cmd:") {
        return which(cmd).is_some();
    }
    which(check).is_some()
}
