//! Selection state and installation plan.

use super::catalog;
use super::detect::{self, EnvInfo, PackageManager};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const BINARIES: &[&str] = &[
    "infinite-shell",
    "infinite-launcher",
    "infinite-lock",
    "infinite-installer",
    "wallpaper-picker",
    "control-panel",
];

pub struct Selection {
    pub selected: HashSet<String>,
    pub defaults: BTreeMap<String, String>,
    pub sys_helper: bool,
    pub sys_udev: bool,
    pub sys_service: bool,
}

impl Selection {
    pub fn new() -> Self {
        let mut selected = HashSet::new();
        let mut defaults = BTreeMap::new();
        for app in catalog::APPS {
            if app.default {
                selected.insert(app.id.to_string());
            }
        }
        for g in catalog::GROUPS {
            if g.select_default {
                if let Some(d) = catalog::default_app(g.id) {
                    defaults.insert(g.id.to_string(), d.id.to_string());
                }
            }
        }
        Self {
            selected,
            defaults,
            sys_helper: true,
            sys_udev: true,
            sys_service: true,
        }
    }

    pub fn set_default(&mut self, group: &str, app_id: &str) {
        self.defaults.insert(group.to_string(), app_id.to_string());
        self.selected.insert(app_id.to_string());
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PkgAction {
    UpdateIndex,
    Install,
}

pub struct PkgStep {
    pub action: PkgAction,
    pub program: String,
    pub args: Vec<String>,
    pub packages: Vec<String>,
    pub env: Vec<(String, String)>,
    pub sudo: bool,
    pub label: String,
}

pub struct Plan {
    pub env: EnvInfo,
    pub installed_apps: Vec<String>,
    pub new_apps: Vec<(String, Vec<String>)>,
    pub unavailable: Vec<(String, String)>,
    pub pkg_steps: Vec<PkgStep>,
    pub copy_bins: Vec<(PathBuf, PathBuf)>,
    pub missing_bins: Vec<String>,
    pub helper_src: Option<PathBuf>,
    pub sys_helper: bool,
    pub sys_udev: bool,
    pub sys_service: bool,
    pub needs_sudo: bool,
    pub defaults_text: String,
    pub terminal_cmd: Option<String>,
    pub actions: Vec<String>,
}

fn filter_packages_available(env: &EnvInfo, pkgs: &[String]) -> Vec<(String, String)> {
    if pkgs.is_empty() {
        return Vec::new();
    }
    match &env.pkg {
        PackageManager::Apt => {
            let lists = Path::new("/var/lib/apt/lists");
            let has_lists = lists
                .read_dir()
                .map(|mut rd| rd.next().is_some())
                .unwrap_or(false);
            if !has_lists {
                return Vec::new();
            }
            let mut cmd = Command::new("apt-cache");
            cmd.arg("show").arg("--no-all-versions");
            cmd.args(pkgs);
            cmd.stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            let Ok(out) = cmd.output() else {
                return Vec::new();
            };
            let text = String::from_utf8_lossy(&out.stdout);
            let found: HashSet<String> = text
                .lines()
                .filter_map(|l| l.strip_prefix("Package: "))
                .map(|s| s.trim().to_string())
                .collect();
            if found.is_empty() {
                return Vec::new();
            }
            pkgs.iter()
                .filter(|p| !found.contains(*p))
                .map(|p| (p.clone(), format!("pacote '{p}' não encontrado em {}", env.pkg.label())))
                .collect()
        }
        PackageManager::Pacman { aur: None } => {
            let mut cmd = Command::new("pacman");
            cmd.arg("-Si");
            cmd.args(pkgs);
            cmd.stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            let Ok(out) = cmd.output() else {
                return Vec::new();
            };
            let text = String::from_utf8_lossy(&out.stdout);
            let found: HashSet<String> = text
                .lines()
                .filter_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    (k.trim() == "Name").then(|| v.trim().to_string())
                })
                .collect();
            if found.is_empty() {
                return Vec::new();
            }
            pkgs.iter()
                .filter(|p| !found.contains(*p))
                .map(|p| (p.clone(), format!("pacote '{p}' não encontrado em pacman")))
                .collect()
        }
        PackageManager::Apk => {
            let mut out = Vec::new();
            for p in pkgs {
                let mut cmd = Command::new("apk");
                cmd.args(["search", "-x", p]);
                cmd.stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                if let Ok(st) = cmd.status() {
                    if !st.success() {
                        out.push((p.clone(), format!("pacote '{p}' não encontrado em apk")));
                    }
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

pub fn bin_dirs(env: &EnvInfo, explicit: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(d) = explicit {
        dirs.push(d.to_path_buf());
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(p) = exe.parent() {
            dirs.push(p.to_path_buf());
        }
    }
    dirs.push(env.home.join(".local/bin"));
    dirs
}

pub fn find_bin(env: &EnvInfo, explicit: Option<&Path>, name: &str) -> Option<PathBuf> {
    for dir in bin_dirs(env, explicit) {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    detect::which(name)
}

fn packages_for_manager(
    env: &EnvInfo,
    packages: &[String],
    sudo: bool,
) -> Vec<PkgStep> {
    let mut steps = Vec::new();
    match &env.pkg {
        PackageManager::Apt => {
            steps.push(PkgStep {
                action: PkgAction::UpdateIndex,
                packages: Vec::new(),
                program: "apt-get".into(),
                args: vec!["update".into()],
                env: vec![("DEBIAN_FRONTEND".into(), "noninteractive".into())],
                sudo,
                label: "Atualizar índices do apt".into(),
            });
            let mut args = vec!["install".into(), "-y".into(), "--no-install-recommends".into()];
            args.extend(packages.iter().cloned());
            steps.push(PkgStep {
                action: PkgAction::Install,
                packages: packages.to_vec(),
                program: "apt-get".into(),
                args,
                env: vec![("DEBIAN_FRONTEND".into(), "noninteractive".into())],
                sudo,
                label: format!("Instalar {} pacote(s) com apt-get", packages.len()),
            });
        }
        PackageManager::Pacman { aur } => {
            let program = aur.clone().unwrap_or_else(|| "pacman".into());
            let mut args = vec!["-S".into(), "--needed".into(), "--noconfirm".into()];
            args.extend(packages.iter().cloned());
            steps.push(PkgStep {
                action: PkgAction::Install,
                packages: packages.to_vec(),
                program,
                args,
                env: vec![],
                sudo,
                label: format!("Instalar {} pacote(s) com pacman", packages.len()),
            });
        }
        PackageManager::Dnf => {
            let mut args = vec![
                "install".into(),
                "-y".into(),
                "--setopt=install_weak_deps=False".into(),
            ];
            args.extend(packages.iter().cloned());
            steps.push(PkgStep {
                action: PkgAction::Install,
                packages: packages.to_vec(),
                program: "dnf".into(),
                args,
                env: vec![],
                sudo,
                label: format!("Instalar {} pacote(s) com dnf", packages.len()),
            });
        }
        PackageManager::Zypper => {
            let mut args = vec![
                "--non-interactive".into(),
                "install".into(),
                "--no-recommends".into(),
            ];
            args.extend(packages.iter().cloned());
            steps.push(PkgStep {
                action: PkgAction::Install,
                packages: packages.to_vec(),
                program: "zypper".into(),
                args,
                env: vec![],
                sudo,
                label: format!("Instalar {} pacote(s) com zypper", packages.len()),
            });
        }
        PackageManager::Apk => {
            let mut args = vec!["add".into(), "--no-cache".into()];
            args.extend(packages.iter().cloned());
            steps.push(PkgStep {
                action: PkgAction::Install,
                packages: packages.to_vec(),
                program: "apk".into(),
                args,
                env: vec![],
                sudo,
                label: format!("Instalar {} pacote(s) com apk", packages.len()),
            });
        }
        PackageManager::Xbps => {
            let mut args = vec!["-Sy".into()];
            args.extend(packages.iter().cloned());
            steps.push(PkgStep {
                action: PkgAction::Install,
                packages: packages.to_vec(),
                program: "xbps-install".into(),
                args,
                env: vec![],
                sudo,
                label: format!("Instalar {} pacote(s) com xbps", packages.len()),
            });
        }
        PackageManager::Emerge => {
            let mut args = vec!["--noreplace".into(), "--quiet".into()];
            args.extend(packages.iter().cloned());
            steps.push(PkgStep {
                action: PkgAction::Install,
                packages: packages.to_vec(),
                program: "emerge".into(),
                args,
                env: vec![],
                sudo,
                label: format!("Instalar {} pacote(s) com emerge", packages.len()),
            });
        }
        PackageManager::Eopkg => {
            let mut args = vec!["install".into(), "-y".into()];
            args.extend(packages.iter().cloned());
            steps.push(PkgStep {
                action: PkgAction::Install,
                packages: packages.to_vec(),
                program: "eopkg".into(),
                args,
                env: vec![],
                sudo,
                label: format!("Instalar {} pacote(s) com eopkg", packages.len()),
            });
        }
        PackageManager::Nix => {
            let mut args = vec![
                "profile".into(),
                "install".into(),
                "--extra-experimental-features".into(),
                "nix-command flakes".into(),
            ];
            args.extend(packages.iter().map(|p| format!("nixpkgs#{p}")));
            steps.push(PkgStep {
                action: PkgAction::Install,
                packages: packages.to_vec(),
                program: "nix".into(),
                args,
                env: vec![],
                sudo: false,
                label: format!("Instalar {} pacote(s) com nix", packages.len()),
            });
        }
        PackageManager::Unknown => {}
    }
    steps
}

pub fn build_plan(
    env: &EnvInfo,
    sel: &Selection,
    bin_dir: Option<&Path>,
) -> Plan {
    let mut installed_apps = Vec::new();
    let mut new_apps: Vec<(String, Vec<String>)> = Vec::new();
    let mut unavailable: Vec<(String, String)> = Vec::new();
    let mut packages: Vec<String> = Vec::new();

    let mut pending: Vec<(&'static catalog::AppDef, Vec<String>)> = Vec::new();
    let mut all_pkgs: Vec<String> = Vec::new();
    for app in catalog::APPS {
        if !sel.selected.contains(app.id) {
            continue;
        }
        if catalog::app_installed(env, app) {
            installed_apps.push(app.name.to_string());
            continue;
        }
        let Some(pkgs) = catalog::app_packages(env, app) else {
            let reason = if !env.pkg.known() {
                "gerenciador de pacotes não detectado".to_string()
            } else {
                format!("sem pacote para {}", env.pkg.label())
            };
            unavailable.push((app.name.to_string(), reason));
            continue;
        };
        for p in &pkgs {
            if !all_pkgs.iter().any(|x| x == p) {
                all_pkgs.push(p.clone());
            }
        }
        pending.push((app, pkgs));
    }
    let missing: std::collections::HashMap<String, String> =
        filter_packages_available(env, &all_pkgs).into_iter().collect();
    for (app, pkgs) in pending {
        let mut ok = Vec::new();
        let mut bad_reason = None;
        for p in pkgs {
            if let Some(reason) = missing.get(&p) {
                bad_reason = Some(reason.clone());
                break;
            }
            if !packages.iter().any(|x| x == &p) {
                packages.push(p.clone());
            }
            ok.push(p);
        }
        if let Some(reason) = bad_reason {
            unavailable.push((app.name.to_string(), reason));
        } else if !ok.is_empty() {
            new_apps.push((app.name.to_string(), ok));
        }
    }

    // Copy binaries into ~/.local/bin.
    let dest_dir = env.home.join(".local/bin");
    let mut copy_bins = Vec::new();
    let mut missing_bins = Vec::new();
    for name in BINARIES {
        let Some(src) = find_bin(env, bin_dir, name) else {
            missing_bins.push((*name).to_string());
            continue;
        };
        let dst = dest_dir.join(name);
        let same = match (std::fs::canonicalize(&src), std::fs::canonicalize(&dst)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        };
        if !same {
            copy_bins.push((src, dst));
        }
    }

    let helper_src = find_bin(env, bin_dir, "infinite-shell");
    let sys_helper = sel.sys_helper && helper_src.is_some();
    let sys_udev = sel.sys_udev;

    let sudo_pkgs = !packages.is_empty() && env.pkg != PackageManager::Nix;
    let needs_sudo = !env.is_root && (sudo_pkgs || sys_helper || sys_udev);
    let pkg_steps = if packages.is_empty() {
        Vec::new()
    } else {
        packages_for_manager(env, &packages, sudo_pkgs)
    };
    let sys_service = sel.sys_service;

    let mut defaults_text = String::new();
    defaults_text.push_str("# gerado pelo instalador do Infinite Shell\n");
    let mut terminal_cmd = None;
    for g in catalog::GROUPS {
        if !g.select_default {
            continue;
        }
        if let Some(id) = sel.defaults.get(g.id) {
            if let Some(app) = catalog::app_by_id(id) {
                // Only persist a default when the app is installed already or
                // was selected for installation; avoid pointing defaults at
                // packages the user opted out of.
                if !sel.selected.contains(app.id) && !catalog::app_installed(env, app) {
                    continue;
                }
                let cmd = app
                    .check
                    .strip_prefix("cmd:")
                    .unwrap_or(app.id)
                    .to_string();
                defaults_text.push_str(&format!("{}={}\n", g.id, app.id));
                defaults_text.push_str(&format!("{}_cmd={}\n", g.id, cmd));
                if g.id == "terminal" {
                    terminal_cmd = Some(cmd);
                }
            }
        }
    }

    let mut actions = Vec::new();
    actions.push("Salvar configuração do Infinite Shell, defaults e integração Matugen".into());
    if !copy_bins.is_empty() {
        actions.push(format!(
            "Copiar {} binário(s) para {}",
            copy_bins.len(),
            dest_dir.display()
        ));
    }
    for s in &pkg_steps {
        match s.action {
            PkgAction::UpdateIndex => actions.push(format!("[root] {}", s.label)),
            PkgAction::Install => {
                let prefix = if s.sudo { "[root] " } else { "" };
                actions.push(format!("{prefix}{}: {}", s.label, packages.join(" ")))
            }
        }
    }
    if sys_helper {
        actions.push(format!(
            "[root] Instalar helper privilegiado e regra sudoers para '{}'",
            env.user
        ));
    }
    if sys_udev {
        actions.push("[root] Instalar regra udev de brilho e liberar grupo video".into());
    }
    if sys_service {
        actions.push("Configurar autostart (Mango, XDG e serviço systemd --user se houver)".into());
    }
    if !missing_bins.is_empty() {
        actions.push(format!(
            "Aviso: binários não encontrados para copiar: {}",
            missing_bins.join(", ")
        ));
    }
    if needs_sudo && !env.has_sudo {
        actions.push("AVISO: sudo não encontrado; ações [root] não poderão ser executadas. Instale sudo ou execute como root.".into());
    }

    Plan {
        env: env.clone(),
        installed_apps,
        new_apps,
        unavailable,
        pkg_steps,
        copy_bins,
        missing_bins,
        helper_src,
        sys_helper,
        sys_udev,
        sys_service,
        needs_sudo,
        defaults_text,
        terminal_cmd,
        actions,
    }
}

impl Plan {
    pub fn summary_lines(&self) -> Vec<String> {
        let env = &self.env;
        let mut out = Vec::new();
        out.push(format!(
            "Ambiente: {} · {} · {} · {}",
            if env.distro_name.is_empty() { "Linux" } else { &env.distro_name },
            env.kernel,
            env.arch,
            env.libc
        ));
        out.push(format!(
            "Pacotes: {} · Init: {} · Sessão: {} · Compositor: {}",
            env.pkg.label(),
            env.init.label(),
            if env.desktop.is_empty() { "n/d" } else { &env.desktop },
            env.compositor
        ));
        let comp = if env.compilers.is_empty() {
            "nenhum".to_string()
        } else {
            env.compilers
                .iter()
                .map(|(n, _)| n.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        out.push(format!(
            "Compiladores C: {}{}",
            comp,
            env.rust
                .as_ref()
                .map(|r| format!(" · {r}"))
                .unwrap_or_default()
        ));
        out.push(format!(
            "Hardware: {} · {} MB RAM · GPU {} · bateria {} · brilho {}",
            env.cpu_model,
            env.mem_total_mb,
            env.gpu,
            if env.battery { "sim" } else { "não" },
            if env.backlight { "sim" } else { "não" }
        ));
        out.push(format!(
            "Usuário: {} (uid {}) · home {} · sudo {}",
            env.user,
            env.uid,
            env.home.display(),
            if env.is_root {
                "root"
            } else if env.has_sudo {
                "disponível"
            } else {
                "ausente"
            }
        ));
        out.push(format!(
            "Destino dos binários: {}",
            env.home.join(".local/bin").display()
        ));
        out.push(String::new());
        out.push("Apps padrão:".to_string());
        let mut any_default = false;
        for g in catalog::GROUPS.iter().filter(|g| g.select_default) {
            let key = format!("{}=", g.id);
            if let Some(line) = self.defaults_text.lines().find(|l| l.starts_with(&key)) {
                let app_id = &line[key.len()..];
                let name = catalog::app_by_id(app_id)
                    .map(|a| a.name)
                    .unwrap_or(app_id);
                out.push(format!("  {:<12} {}", g.title, name));
                any_default = true;
            }
        }
        if !any_default {
            out.push("  (nenhum app padrão selecionado/instalado)".into());
        }
        out.push(String::new());
        if self.new_apps.is_empty() && self.unavailable.is_empty() {
            out.push("Nenhum app novo selecionado para instalar.".into());
        } else {
            out.push("Apps selecionados para instalar:".into());
            for (name, pkgs) in &self.new_apps {
                out.push(format!("  + {:<16} → {}", name, pkgs.join(" ")));
            }
        }
        if !self.installed_apps.is_empty() {
            out.push(format!(
                "Já instalados: {}",
                self.installed_apps.join(", ")
            ));
        }
        if !self.unavailable.is_empty() {
            out.push(String::new());
            out.push("Sem pacote automático (instale manualmente se quiser):".into());
            for (name, reason) in &self.unavailable {
                out.push(format!("  ! {name}: {reason}"));
            }
        }
        out.push(String::new());
        out.push("Ações planejadas:".into());
        for (i, a) in self.actions.iter().enumerate() {
            out.push(format!("  {}. {}", i + 1, a));
        }
        out.push(String::new());
        if self.needs_sudo && !self.env.has_sudo && !self.env.is_root {
            out.push("Sudo: NÃO ENCONTRADO. Instale sudo ou execute como root; as ações [root] falharão.".into());
        } else if self.needs_sudo {
            out.push("Sudo: a senha será pedida UMA única vez e reutilizada nas ações [root]. ".into());
        } else if self.env.is_root {
            out.push("Executando como root: nenhuma senha necessária.".into());
        } else {
            out.push("Nenhuma ação privilegiada selecionada.".into());
        }
        out
    }
}
