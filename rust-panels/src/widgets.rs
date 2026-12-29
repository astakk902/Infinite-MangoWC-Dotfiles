//! Native widget catalog, remote widget store manifests and command widgets.

use crate::config::{cache_dir, data_dir, home};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct WidgetDef {
    pub id: String,
    pub name: String,
    pub description: String,
    pub glyph: char,
    pub category: String,
    pub default_slot: String,
    pub builtin: bool,
    pub command: Option<String>,
    pub interval: u64,
    pub max_chars: usize,
}

impl WidgetDef {
    pub fn installed_in(&self, slots: &[Vec<String>]) -> bool {
        slots.iter().any(|s| s.iter().any(|w| w == &self.id))
    }
}

/// Built-in widgets ready to install from the store.
pub fn builtin_catalog() -> Vec<WidgetDef> {
    let w = |id: &str, name: &str, desc: &str, glyph: char, cat: &str, slot: &str| WidgetDef {
        id: id.into(),
        name: name.into(),
        description: desc.into(),
        glyph,
        category: cat.into(),
        default_slot: slot.into(),
        builtin: true,
        command: None,
        interval: 0,
        max_chars: 0,
    };
    vec![
        w("music", "Música + Letra", "Faixa atual com letra sincronizada no centro da barra; clique abre o painel de música.", '\u{f001}', "Mídia", "center"),
        w("weather", "Clima", "Temperatura atual e ícone do tempo; clique abre a previsão semanal.", '\u{f0c2}', "Informação", "right"),
        w("system", "CPU e RAM", "Uso de processador e memória em tempo real. Clique abre o centro de controle.", '\u{f2db}', "Sistema", "right"),
        w("battery", "Bateria", "Carga, estado de energia e consumo em watts.", '\u{f240}', "Sistema", "right"),
        w("volume", "Volume", "Volume e mudo do sink padrão; use o scroll para ajustar.", '\u{f028}', "Sistema", "right"),
        w("network", "Rede / Wi-Fi", "SSID conectado, sinal ou Ethernet.", '\u{f1eb}', "Sistema", "right"),
        w("clock", "Relógio", "Hora e data; clique abre o centro de controle.", '\u{f017}', "Informação", "right"),
        w("workspaces", "Áreas de trabalho", "Tags 1–9 do Mango com indicador da ativa e urgentes.", '\u{f009}', "Compositor", "left"),
        w("window", "Janela ativa", "Título do cliente focado no compositor.", '\u{f2d0}', "Compositor", "left"),
        w("launcher", "Lançador", "Botão que abre o lançador de aplicativos com layouts configuráveis.", '\u{f00a}', "Navegação", "left"),
        w("profile", "Perfil", "Avatar e nome do usuário; clique abre perfil e usuários.", '\u{f007}', "Pessoal", "right"),
        w("palette", "Paleta", "Cor primária atual; clique abre o seletor de paleta e apps.", '\u{f53f}', "Aparência", "right"),
        w("power", "Energia", "Indicador do modo de energia; clique abre os modos de energia.", '\u{f0e7}', "Sistema", "right"),
        w("cava", "Visualizador Cava", "Mini equalizador animado quando há música tocando (consome mais CPU).", '\u{f130}', "Mídia", "right"),
    ]
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CustomWidget {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub glyph: String,
    #[serde(default = "default_slot")]
    pub slot: String,
    pub command: String,
    #[serde(default = "default_interval")]
    pub interval: u64,
    #[serde(default = "default_max_chars")]
    pub max_chars: usize,
}

fn default_slot() -> String {
    "right".into()
}
fn default_interval() -> u64 {
    15
}
fn default_max_chars() -> usize {
    28
}

impl CustomWidget {
    pub fn glyph_char(&self) -> char {
        self.glyph.chars().next().unwrap_or('\u{f0ad}')
    }
    pub fn to_def(&self) -> WidgetDef {
        WidgetDef {
            id: self.id.clone(),
            name: self.name.clone(),
            description: self.description.clone(),
            glyph: self.glyph_char(),
            category: "Comunidade".into(),
            default_slot: self.slot.clone(),
            builtin: false,
            command: Some(self.command.clone()),
            interval: self.interval.max(2),
            max_chars: self.max_chars.max(4),
        }
    }
}

fn custom_dir() -> PathBuf {
    data_dir().join("widgets")
}

pub fn load_custom_widgets() -> Vec<CustomWidget> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(custom_dir()) else { return out };
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("toml") && p.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&p) else { continue };
        let parsed = if p.extension().and_then(|x| x.to_str()) == Some("json") {
            serde_json::from_str::<CustomWidget>(&text).ok()
        } else {
            toml::from_str::<CustomWidget>(&text).ok()
        };
        if let Some(mut w) = parsed {
            if w.id.trim().is_empty() || w.command.trim().is_empty() {
                continue;
            }
            w.id = w.id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
            if w.id.is_empty() {
                continue;
            }
            out.push(w);
        }
    }
    out
}

pub fn save_custom_widget(w: &CustomWidget) -> Result<(), String> {
    let dir = custom_dir();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{}.toml", w.id));
    let text = toml::to_string_pretty(w).map_err(|e| e.to_string())?;
    fs::write(path, text).map_err(|e| e.to_string())
}

pub fn remove_custom_widget(id: &str) {
    let _ = fs::remove_file(custom_dir().join(format!("{id}.toml")));
    let _ = fs::remove_file(custom_dir().join(format!("{id}.json")));
}

/// Fetches a community widget index JSON asynchronously.
pub fn fetch_index(url: String) -> Receiver<Result<Vec<CustomWidget>, String>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let res = (|| -> Result<Vec<CustomWidget>, String> {
            if url.trim().is_empty() {
                return Ok(Vec::new());
            }
            let cached = cache_dir().join("widget-index.json");
            let fetch = || -> Result<String, String> {
                let out = Command::new("curl")
                    .args(["-fsS", "--max-time", "8", "-A", "InfiniteShell/1.0", &url])
                    .output()
                    .map_err(|e| e.to_string())?;
                if !out.status.success() {
                    return Err("índice indisponível".into());
                }
                Ok(String::from_utf8_lossy(&out.stdout).to_string())
            };
            let text = match fetch() {
                Ok(t) => {
                    if let Some(p) = cached.parent() {
                        let _ = fs::create_dir_all(p);
                    }
                    let _ = fs::write(&cached, &t);
                    t
                }
                Err(e) => {
                    if let Ok(t) = fs::read_to_string(&cached) {
                        t
                    } else {
                        return Err(e);
                    }
                }
            };
            let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            let arr = v.get("widgets").and_then(|x| x.as_array()).cloned().unwrap_or_else(|| v.as_array().cloned().unwrap_or_default());
            let mut out = Vec::new();
            for item in arr {
                if let Ok(w) = serde_json::from_value::<CustomWidget>(item) {
                    if !w.id.is_empty() && !w.command.is_empty() {
                        out.push(w);
                    }
                }
            }
            Ok(out)
        })();
        let _ = tx.send(res);
    });
    rx
}

struct RunningCustom {
    stop: Arc<AtomicBool>,
}

/// Runs command widgets in background threads with their configured interval.
pub struct CustomWidgetRunner {
    outputs: Arc<Mutex<HashMap<String, String>>>,
    running: HashMap<String, RunningCustom>,
}

impl CustomWidgetRunner {
    pub fn new() -> Self {
        Self { outputs: Arc::new(Mutex::new(HashMap::new())), running: HashMap::new() }
    }

    pub fn sync(&mut self, widgets: &[CustomWidget]) {
        let wanted: HashSet<String> = widgets.iter().map(|w| w.id.clone()).collect();
        let stale: Vec<String> = self.running.keys().filter(|k| !wanted.contains(*k)).cloned().collect();
        for id in stale {
            if let Some(r) = self.running.remove(&id) {
                r.stop.store(true, Ordering::Relaxed);
            }
            if let Ok(mut o) = self.outputs.lock() {
                o.remove(&id);
            }
        }
        for w in widgets {
            if self.running.contains_key(&w.id) {
                continue;
            }
            let stop = Arc::new(AtomicBool::new(false));
            let outputs = self.outputs.clone();
            let stop2 = stop.clone();
            let id = w.id.clone();
            let cmd = w.command.clone();
            let interval = Duration::from_secs(w.interval.clamp(2, 3600));
            thread::spawn(move || {
                while !stop2.load(Ordering::Relaxed) {
                    if let Ok(out) = Command::new("sh").arg("-c").arg(&cmd).output() {
                        if out.status.success() {
                            let s = String::from_utf8_lossy(&out.stdout);
                            let line = s.lines().next().unwrap_or("").trim().to_string();
                            if let Ok(mut o) = outputs.lock() {
                                o.insert(id.clone(), line);
                            }
                        }
                    }
                    // Sleep in small steps so uninstall stops the thread quickly.
                    let mut waited = 0u64;
                    while waited < interval.as_secs() && !stop2.load(Ordering::Relaxed) {
                        thread::sleep(Duration::from_millis(250));
                        waited += 1;
                    }
                }
            });
            self.running.insert(w.id.clone(), RunningCustom { stop });
        }
    }

    pub fn output(&self, id: &str) -> Option<String> {
        self.outputs.lock().ok()?.get(id).cloned()
    }
}

pub fn default_command_widgets_fallback() -> Vec<CustomWidget> {
    vec![
        CustomWidget {
            id: "uptime".into(),
            name: "Uptime".into(),
            description: "Tempo desde o boot (uptime -p).".into(),
            glyph: "\u{f017}".into(),
            slot: "right".into(),
            command: "uptime -p 2>/dev/null || cut -d. -f1 /proc/uptime".into(),
            interval: 60,
            max_chars: 24,
        },
        CustomWidget {
            id: "kernel".into(),
            name: "Kernel".into(),
            description: "Versão do kernel em execução.".into(),
            glyph: "\u{f2db}".into(),
            slot: "right".into(),
            command: "uname -r".into(),
            interval: 3600,
            max_chars: 20,
        },
        CustomWidget {
            id: "disk".into(),
            name: "Disco /".into(),
            description: "Uso percentual da partição raiz.".into(),
            glyph: "\u{f0a0}".into(),
            slot: "right".into(),
            command: "df -h / | awk 'NR==2{print $5}'".into(),
            interval: 30,
            max_chars: 8,
        },
        CustomWidget {
            id: "load".into(),
            name: "Carga do sistema".into(),
            description: "Load average de 1, 5 e 15 minutos.".into(),
            glyph: "\u{f0e4}".into(),
            slot: "right".into(),
            command: "cut -d' ' -f1-3 /proc/loadavg".into(),
            interval: 5,
            max_chars: 18,
        },
    ]
}

pub fn widget_display_name(id: &str) -> String {
    builtin_catalog()
        .into_iter()
        .find(|w| w.id == id)
        .or_else(|| load_custom_widgets().into_iter().find(|w| w.id == id).map(|w| w.to_def()))
        .map(|w| w.name)
        .unwrap_or_else(|| id.to_string())
}

pub fn local_widgets_dir_hint() -> PathBuf {
    home().join(".local/share/infinite-shell/widgets")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_has_music_center() {
        let c = builtin_catalog();
        let music = c.iter().find(|w| w.id == "music").unwrap();
        assert_eq!(music.default_slot, "center");
        assert!(c.len() >= 12);
    }
}
