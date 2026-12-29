//! User accounts, display names and avatar handling.

use crate::config::home;
use crate::draw::round_pixmap;
use std::fs;
use std::path::{Path, PathBuf};
use tiny_skia::Pixmap;

#[derive(Clone, Debug, Default)]
pub struct SystemUser {
    pub name: String,
    pub uid: u32,
    pub gid: u32,
    pub gecos: String,
    pub home: String,
    pub shell: String,
}

pub fn current_username() -> String {
    if let Ok(u) = std::env::var("USER") {
        if !u.is_empty() {
            return u;
        }
    }
    let uid = unsafe { libc::getuid() };
    system_users()
        .into_iter()
        .find(|u| u.uid == uid)
        .map(|u| u.name)
        .unwrap_or_else(|| "user".into())
}

pub fn user_home(name: &str) -> String {
    system_users()
        .into_iter()
        .find(|u| u.name == name)
        .map(|u| u.home)
        .unwrap_or_else(|| home().to_string_lossy().to_string())
}

/// Lists human users from /etc/passwd (uid >= 1000 or the current user).
pub fn system_users() -> Vec<SystemUser> {
    let mut out = Vec::new();
    let current = std::env::var("USER").unwrap_or_default();
    let cur_uid = unsafe { libc::getuid() };
    if let Ok(text) = fs::read_to_string("/etc/passwd") {
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = line.split(':').collect();
            if parts.len() < 7 {
                continue;
            }
            let name = parts[0].to_string();
            let uid: u32 = match parts[2].parse() {
                Ok(v) => v,
                Err(_) => continue,
            };
            let gid: u32 = parts[3].parse().unwrap_or(uid);
            let gecos = parts[4].split(',').next().unwrap_or("").trim().to_string();
            let shell = parts[6].to_string();
            let is_login_shell = !(shell.ends_with("nologin") || shell.ends_with("false") || shell.is_empty());
            let human = uid >= 1000 || uid == cur_uid || name == current;
            if !human || !is_login_shell || name == "nobody" {
                continue;
            }
            out.push(SystemUser {
                name,
                uid,
                gid,
                gecos,
                home: parts[5].to_string(),
                shell,
            });
        }
    }
    out.sort_by_key(|u| u.uid);
    if out.is_empty() {
        let name = current_username();
        out.push(SystemUser {
            name,
            uid: cur_uid,
            gid: unsafe { libc::getgid() },
            gecos: String::new(),
            home: home().to_string_lossy().to_string(),
            shell: "/bin/sh".into(),
        });
    }
    out
}

pub fn display_name(cfg_name: &str) -> String {
    if !cfg_name.trim().is_empty() {
        return cfg_name.trim().to_string();
    }
    let cur = current_username();
    if let Some(u) = system_users().into_iter().find(|u| u.name == cur) {
        if !u.gecos.is_empty() {
            return u.gecos;
        }
    }
    let mut chars = cur.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => "Usuário".into(),
    }
}

pub fn initial_of(name: &str) -> String {
    name.trim().chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into())
}

fn is_image(p: &Path) -> bool {
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp")
}

/// Lists avatar images found in the shell config, ~/.face and common folders.
pub fn avatar_candidates() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let h = home();
    for name in [".face", ".face.icon"] {
        let p = h.join(name);
        if p.is_file() && is_image(&p) && !out.contains(&p) {
            out.push(p);
        }
    }
    let dirs = [
        crate::config::config_dir().join("avatars"),
        h.join("Imagens/avatars"),
        h.join("Imagens/avatares"),
        h.join("Imagens"),
        h.join("Pictures"),
    ];
    for d in dirs {
        if let Ok(rd) = fs::read_dir(&d) {
            let mut found: Vec<PathBuf> = rd
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && is_image(p))
                .collect();
            found.sort();
            for p in found {
                if out.len() >= 24 {
                    return out;
                }
                if !out.contains(&p) {
                    out.push(p);
                }
            }
        }
    }
    out
}

pub fn configured_avatar(cfg_avatar: &str) -> Option<PathBuf> {
    if !cfg_avatar.trim().is_empty() {
        let p = crate::config::expand_tilde(cfg_avatar.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    let h = home();
    for name in [".face", ".face.icon"] {
        let p = h.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub fn avatar_for_user(user: &SystemUser) -> Option<PathBuf> {
    let h = PathBuf::from(&user.home);
    for name in [".face", ".face.icon"] {
        let p = h.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    let dir = h.join(".config/infinite-shell/avatars");
    if let Ok(rd) = fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() && is_image(&p) {
                return Some(p);
            }
        }
    }
    None
}

/// Loads and center-crops an avatar to a round pixmap of `size` pixels.
pub fn load_avatar(path: &Path, size: u32) -> Option<Pixmap> {
    let img = image::open(path).ok()?;
    let (w, h) = (img.width().max(1), img.height().max(1));
    let side = w.min(h);
    let x = (w - side) / 2;
    let y = (h - side) / 2;
    let cropped = img.crop_imm(x, y, side, side);
    let resized = cropped.resize_exact(size, size, image::imageops::FilterType::Triangle).to_rgba8();
    // Convert RGBA -> tiny-skia Pixmap.
    let mut pm = Pixmap::new(size, size)?;
    for (src, dst) in resized.pixels().zip(pm.data_mut().chunks_exact_mut(4)) {
        dst[0] = src[0];
        dst[1] = src[1];
        dst[2] = src[2];
        dst[3] = src[3];
    }
    round_pixmap(&pm, size as f32 / 2.0)
}

pub fn write_avatar_from_bytes(data: &[u8], ext: &str) -> Result<PathBuf, String> {
    let dir = crate::config::config_dir().join("avatars");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let ext = match ext.to_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "webp" => ext.to_lowercase(),
        _ => return Err("formato de imagem não suportado".into()),
    };
    let path = dir.join(format!("avatar.{ext}"));
    fs::write(&path, data).map_err(|e| e.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn display_name_uses_config_first() {
        assert_eq!(display_name("Ana"), "Ana");
        assert!(!display_name("").is_empty());
    }
}
