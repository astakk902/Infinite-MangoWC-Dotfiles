//! Freedesktop `.desktop` scanning and application launching.

use crate::config::home;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug, Default)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub generic: String,
    pub comment: String,
    pub exec: String,
    pub icon: String,
    pub terminal: bool,
    pub categories: Vec<String>,
    pub keywords: Vec<String>,
    pub path: PathBuf,
}

impl AppEntry {
    pub fn search_text(&self) -> String {
        format!(
            "{} {} {} {} {}",
            self.name,
            self.generic,
            self.comment,
            self.id,
            self.keywords.join(" ")
        )
        .to_lowercase()
    }
}

fn data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(x) = std::env::var("XDG_DATA_HOME") {
        if !x.is_empty() {
            dirs.push(PathBuf::from(x));
        }
    }
    dirs.push(home().join(".local/share"));
    if let Ok(x) = std::env::var("XDG_DATA_DIRS") {
        for p in x.split(':') {
            if !p.is_empty() {
                dirs.push(PathBuf::from(p));
            }
        }
    } else {
        dirs.push(PathBuf::from("/usr/local/share"));
        dirs.push(PathBuf::from("/usr/share"));
    }
    dirs
}

pub fn load_apps() -> Vec<AppEntry> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut apps = Vec::new();
    for base in data_dirs() {
        let dir = base.join("applications");
        scan_dir(&dir, "", &mut seen, &mut apps, 0);
    }
    for app in builtin_apps() {
        if seen.insert(app.id.clone()) {
            apps.push(app);
        }
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

/// Some Linux apps (Papirus, Adwaita) ship no .desktop file on this system;
/// keep them available in the catalog so the launcher/dock can show them.
pub fn builtin_apps() -> Vec<AppEntry> {
    vec![
        AppEntry {
            id: "papirus".into(),
            name: "Papirus".into(),
            generic: "Galeria de imagens".into(),
            comment: "Visualizador de imagens".into(),
            exec: "papirus".into(),
            icon: "papirus".into(),
            terminal: false,
            categories: vec!["Graphics".into(), "Utility".into()],
            keywords: vec!["papirus".into(), "image".into(), "gallery".into()],
            path: PathBuf::new(),
        },
        AppEntry {
            id: "adwaita".into(),
            name: "Adwaita".into(),
            generic: "Utilitários GNOME".into(),
            comment: "Utilitários do GNOME".into(),
            exec: "adwaita".into(),
            icon: "adwaita".into(),
            terminal: false,
            categories: vec!["Utility".into(), "Settings".into()],
            keywords: vec!["adwaita".into(), "gnome".into(), "utility".into()],
            path: PathBuf::new(),
        },
    ]
}

fn scan_dir(dir: &Path, prefix: &str, seen: &mut HashSet<String>, apps: &mut Vec<AppEntry>, depth: u32) {
    if depth > 3 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let path = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            scan_dir(&path, &format!("{prefix}{name}-"), seen, apps, depth + 1);
            continue;
        }
        if !name.ends_with(".desktop") {
            continue;
        }
        let id = format!("{prefix}{}", name.trim_end_matches(".desktop"));
        if !seen.insert(id.clone()) {
            continue;
        }
        match parse_desktop(&path, &id) {
            Some(app) => apps.push(app),
            None => {
                // Keep the id marked seen even if hidden so lower priority
                // overrides still work.
            }
        }
    }
}

fn parse_desktop(path: &Path, id: &str) -> Option<AppEntry> {
    let text = fs::read_to_string(path).ok()?;
    let mut in_entry = false;
    let mut kv: Vec<(String, String)> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            if in_entry {
                break;
            }
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            kv.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    let get = |key: &str| -> Option<String> {
        kv.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    };
    let get_loc = |key: &str| -> Option<String> {
        for suffix in ["[pt_BR]", "[pt]", "[en_US]", "[en]"] {
            if let Some((_, v)) = kv.iter().find(|(k, _)| k == &format!("{key}{suffix}")) {
                if !v.is_empty() {
                    return Some(v.clone());
                }
            }
        }
        get(key)
    };
    let typ = get("Type").unwrap_or_else(|| "Application".into());
    if typ != "Application" {
        return None;
    }
    if get("Hidden").map(|v| v == "true").unwrap_or(false) {
        return None;
    }
    if get("NoDisplay").map(|v| v == "true").unwrap_or(false) {
        return None;
    }
    let exec = get("Exec")?;
    if exec.trim().is_empty() {
        return None;
    }
    let name = get_loc("Name").unwrap_or_else(|| id.to_string());
    let generic = get_loc("GenericName").unwrap_or_default();
    let comment = get_loc("Comment").unwrap_or_default();
    let terminal = get("Terminal").map(|v| v == "true").unwrap_or(false);
    let categories = get("Categories")
        .map(|s| s.split(';').filter(|x| !x.is_empty()).map(String::from).collect())
        .unwrap_or_default();
    let keywords = get("Keywords")
        .map(|s| {
            s.split(';')
                .filter(|x| !x.is_empty())
                .map(|x| x.to_lowercase())
                .collect()
        })
        .unwrap_or_default();
    Some(AppEntry {
        id: id.to_string(),
        name,
        generic,
        comment,
        exec,
        icon: get("Icon").unwrap_or_default(),
        terminal,
        categories,
        keywords,
        path: path.to_path_buf(),
    })
}

/// Splits an Exec line respecting quotes and backslash escapes.
pub fn split_exec(exec: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = exec.chars().peekable();
    let mut in_single = false;
    let mut in_double = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' if in_double => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            c if c.is_whitespace() && !in_single && !in_double => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn clean_exec(entry: &AppEntry, terminal_override: &str, extra_arg: Option<&str>) -> (String, Vec<String>) {
    let mut tokens = split_exec(&entry.exec);
    let mut out = Vec::new();
    for t in tokens.drain(..) {
        match t.as_str() {
            "%f" | "%F" | "%u" | "%U" | "%i" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => continue,
            "%c" => out.push(entry.name.clone()),
            "%k" => out.push(entry.path.to_string_lossy().to_string()),
            _ => {
                // Field codes can be embedded in a larger argument.
                let mut s = t;
                s = s.replace("%c", &entry.name);
                s = s.replace("%k", &entry.path.to_string_lossy());
                for code in ["%f", "%F", "%u", "%U", "%i", "%d", "%D", "%n", "%N", "%v", "%m"] {
                    s = s.replace(code, "");
                }
                if !s.is_empty() {
                    out.push(s);
                }
            }
        }
    }
    if let Some(a) = extra_arg {
        out.push(a.to_string());
    }
    if out.is_empty() {
        return (String::new(), out);
    }
    if entry.terminal {
        let term = if terminal_override.trim().is_empty() { "foot" } else { terminal_override.trim() };
        let mut args = vec!["-e".to_string()];
        args.extend(out);
        (term.to_string(), args)
    } else {
        let prog = out.remove(0);
        (prog, out)
    }
}

pub fn launch_app(entry: &AppEntry, terminal_override: &str) -> Result<(), String> {
    launch_exec(entry, terminal_override, None)
}

pub fn launch_exec(entry: &AppEntry, terminal_override: &str, extra_arg: Option<&str>) -> Result<(), String> {
    let (prog, args) = clean_exec(entry, terminal_override, extra_arg);
    if prog.is_empty() {
        return Err("Exec vazio".into());
    }
    spawn_detached(&prog, &args)
}

pub fn spawn_detached(prog: &str, args: &[String]) -> Result<(), String> {
    let mut cmd = Command::new(prog);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .current_dir(home());
    let mut child = cmd.spawn().map_err(|e| format!("{prog}: {e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn shell_command(line: &str) -> Result<(), String> {
    // Simple command line splitter used for custom/manual commands.
    let tokens = split_exec(line);
    if tokens.is_empty() {
        return Err("comando vazio".into());
    }
    spawn_detached(&tokens[0], &tokens[1..])
}

pub fn find_app<'a>(apps: &'a [AppEntry], id: &str) -> Option<&'a AppEntry> {
    if let Some(a) = apps.iter().find(|a| a.id == id) {
        return Some(a);
    }
    let low = id.to_lowercase();
    if let Some(a) = apps.iter().find(|a| a.id.to_lowercase().ends_with(&low)) {
        return Some(a);
    }
    if let Some(a) = apps.iter().find(|a| a.name.to_lowercase() == low) {
        return Some(a);
    }
    apps.iter().find(|a| {
        let first = split_exec(&a.exec).into_iter().next().unwrap_or_default();
        let base = Path::new(&first).file_name().map(|f| f.to_string_lossy().to_lowercase()).unwrap_or_default();
        base == low || base.contains(&low) || a.id.to_lowercase().contains(&low)
    })
}

pub fn find_for_appid<'a>(apps: &'a [AppEntry], appid: &str) -> Option<&'a AppEntry> {
    if let Some(a) = apps.iter().find(|a| a.id == appid) {
        return Some(a);
    }
    // Desktop ids sometimes differ from Wayland app_id (reverse-DNS vs short).
    let short = appid.rsplit('.').next().unwrap_or(appid);
    apps.iter().find(|a| {
        let aid = a.id.to_lowercase();
        let ex = a.exec.to_lowercase();
        let low = appid.to_lowercase();
        aid == low
            || aid.ends_with(&format!(".{short}"))
            || aid == short.to_lowercase()
            || low.starts_with(&aid)
            || ex.contains(&low)
            || ex.split_whitespace().next().map(|p| Path::new(p).file_name().and_then(|f| f.to_str()).unwrap_or("") == low).unwrap_or(false)
    })
}

/// Returns a Nerd Font glyph for an application, based on icon/categories.
pub fn app_glyph(app: &AppEntry) -> char {
    let icon = app.icon.to_lowercase();
    let id = app.id.to_lowercase();
    let cats = app.categories.join(";").to_lowercase();
    let hay = format!("{icon} {id} {cats} {}", app.exec.to_lowercase());
    if hay.contains("terminal") || hay.contains("foot") || hay.contains("kitty") || hay.contains("alacritty") || hay.contains("console") {
        '\u{f120}'
    } else if hay.contains("firefox") || hay.contains("chrom") || hay.contains("browser") || hay.contains("web") || hay.contains("zen") {
        '\u{f0ac}'
    } else if hay.contains("dolphin") || hay.contains("filemanager") || hay.contains("file-manager") || hay.contains("nautilus") || hay.contains("thunar") || hay.contains("folder") {
        '\u{f07b}'
    } else if hay.contains("lollypop") || hay.contains("music") || hay.contains("spotify") || hay.contains("audio") || hay.contains("rhythmbox") {
        '\u{f001}'
    } else if hay.contains("mpv") || hay.contains("vlc") || hay.contains("video") || hay.contains("player") {
        '\u{f03d}'
    } else if hay.contains("code") || hay.contains("codium") || hay.contains("editor") || hay.contains("development") || hay.contains("ide") {
        '\u{f121}'
    } else if hay.contains("gimp") || hay.contains("graphics") || hay.contains("photo") || hay.contains("image") || hay.contains("krita") {
        '\u{f03e}'
    } else if hay.contains("setting") || hay.contains("preference") || hay.contains("system") || hay.contains("control") {
        '\u{f013}'
    } else if hay.contains("papirus") {
        '\u{f073}'
    } else if hay.contains("adwaita") {
        '\u{f0e1}'
    } else if hay.contains("game") || hay.contains("steam") {
        '\u{f11b}'
    } else if hay.contains("mail") || hay.contains("thunderbird") {
        '\u{f0e0}'
    } else if hay.contains("calculator") {
        '\u{f1ec}'
    } else if hay.contains("text") || hay.contains("office") || hay.contains("writer") || hay.contains("libreoffice") {
        '\u{f15c}'
    } else {
        '\u{f15b}'
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_quotes() {
        let a = split_exec("env FOO=bar \"my prog\" --flag 'x y' %U");
        assert_eq!(a, vec!["env", "FOO=bar", "my prog", "--flag", "x y", "%U"]);
    }

    #[test]
    fn field_codes() {
        let e = AppEntry {
            id: "foot".into(),
            name: "Foot".into(),
            exec: "foot --server %U".into(),
            terminal: false,
            ..Default::default()
        };
        let (p, a) = clean_exec(&e, "foot", None);
        assert_eq!(p, "foot");
        assert_eq!(a, vec!["--server"]);
    }
}
