use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug)]
pub struct AppEntry {
    pub name: String,
    pub generic: String,
    pub keywords: String,
    pub exec: String,
    pub terminal: bool,
}

fn data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let home = env::var_os("HOME").map(PathBuf::from);
    let data_home = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".local/share")));
    if let Some(d) = data_home {
        dirs.push(d);
    }
    let data_dirs = env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    for d in data_dirs.split(':').filter(|s| !s.is_empty()) {
        dirs.push(PathBuf::from(d));
    }
    dirs
}

fn locale_candidates() -> Vec<String> {
    let locale = env::var("LC_ALL")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| env::var("LC_MESSAGES").ok().filter(|s| !s.is_empty()))
        .or_else(|| env::var("LANG").ok().filter(|s| !s.is_empty()))
        .unwrap_or_default();
    let locale = locale.split(['.', '@']).next().unwrap_or("");
    let mut out = Vec::new();
    if !locale.is_empty() && locale != "C" && locale != "POSIX" {
        out.push(locale.to_string());
        if let Some(lang) = locale.split('_').next() {
            if lang != locale {
                out.push(lang.to_string());
            }
        }
    }
    out
}

fn current_desktops() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(names) = env::var("XDG_CURRENT_DESKTOP") {
        for name in names.split(':').filter(|s| !s.is_empty()) {
            out.push(name.to_lowercase());
        }
    }
    out.push("mango".into());
    out
}

fn walk_desktop_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_desktop_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "desktop") {
            out.push(path);
        }
    }
}

fn parse_desktop_file(path: &Path, id: &str, locales: &[String], desktops: &[String]) -> Option<AppEntry> {
    let content = fs::read_to_string(path).ok()?;
    let mut values: HashMap<String, String> = HashMap::new();
    let mut in_main = false;
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_main = line == "[Desktop Entry]";
            continue;
        }
        if !in_main {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            values.insert(key.trim().to_string(), value.trim().to_string());
        }
    }

    if values.get("Type").is_some_and(|t| t != "Application") {
        return None;
    }
    if values.get("NoDisplay").is_some_and(|v| v == "true")
        || values.get("Hidden").is_some_and(|v| v == "true")
    {
        return None;
    }
    let show_list = |key: &str| -> Vec<String> {
        values
            .get(key)
            .map(|v| v.split(';').filter(|s| !s.is_empty()).map(|s| s.to_lowercase()).collect())
            .unwrap_or_default()
    };
    let only = show_list("OnlyShowIn");
    if !only.is_empty() && !only.iter().any(|d| desktops.contains(d)) {
        return None;
    }
    let not = show_list("NotShowIn");
    if not.iter().any(|d| desktops.contains(d)) {
        return None;
    }

    let get = |base: &str| -> Option<String> {
        for loc in locales {
            if let Some(v) = values.get(&format!("{base}[{loc}]")) {
                return Some(v.clone());
            }
        }
        values.get(base).cloned()
    };

    let exec = values.get("Exec")?.clone();
    let name = get("Name").unwrap_or_else(|| id.to_string());
    Some(AppEntry {
        name,
        generic: get("GenericName").unwrap_or_default(),
        keywords: get("Keywords").unwrap_or_default(),
        exec,
        terminal: values.get("Terminal").is_some_and(|v| v == "true"),
    })
}

pub fn load() -> Vec<AppEntry> {
    let locales = locale_candidates();
    let desktops = current_desktops();
    let mut seen: HashMap<String, AppEntry> = HashMap::new();

    for base in data_dirs() {
        let apps_dir = base.join("applications");
        let mut files = Vec::new();
        walk_desktop_files(&apps_dir, &mut files);
        for path in files {
            let rel = path.strip_prefix(&apps_dir).unwrap_or(&path);
            let id = rel.to_string_lossy().trim_end_matches(".desktop").replace('/', "-");
            if seen.contains_key(&id) {
                continue;
            }
            if let Some(entry) = parse_desktop_file(&path, &id, &locales, &desktops) {
                seen.insert(id, entry);
            }
        }
    }

    let mut entries: Vec<AppEntry> = seen.into_values().collect();
    entries.sort_by_key(|e| e.name.to_lowercase());
    entries
}

/// Remove Exec field codes (%f, %U, %i, ...) as defined by the desktop entry spec.
fn clean_exec(exec: &str) -> String {
    let mut out = String::with_capacity(exec.len());
    let mut chars = exec.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        match chars.peek().copied() {
            Some('%') => {
                chars.next();
                out.push('%');
            }
            Some(c) if "fFuUdDnNickvm".contains(c) => {
                chars.next();
            }
            _ => out.push('%'),
        }
    }
    out
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

impl AppEntry {
    pub fn launch(&self) {
        let exec = clean_exec(&self.exec);
        if exec.trim().is_empty() {
            return;
        }
        let command = if self.terminal {
            let term = env::var("TERMINAL").unwrap_or_else(|_| "foot".into());
            format!("{term} -e sh -c {}", shell_quote(&format!("exec {exec}")))
        } else {
            format!("exec {exec}")
        };
        let _ = Command::new("sh")
            .arg("-c")
            .arg(command)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}
