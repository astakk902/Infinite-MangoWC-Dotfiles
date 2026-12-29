//! Audio visualizer (Cava) and a real PipeWire filter-chain equalizer.

use crate::config::{cache_dir, config_dir, Config};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub struct EqPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub gains: [f32; 10],
}

/// 10 bands: 31Hz, 62Hz, 125Hz, 250Hz, 500Hz, 1kHz, 2kHz, 4kHz, 8kHz, 16kHz.
pub const EQ_PRESETS: &[EqPreset] = &[
    EqPreset { id: "flat", name: "Flat", desc: "Sem alterações", gains: [0.0; 10] },
    EqPreset {
        id: "bass",
        name: "Bass",
        desc: "Graves reforçados",
        gains: [6.0, 5.0, 4.0, 2.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0],
    },
    EqPreset {
        id: "voice",
        name: "Voice",
        desc: "Voz e podcasts",
        gains: [-2.5, -1.5, 0.0, 2.0, 3.5, 3.5, 2.5, 1.0, 0.0, -1.0],
    },
    EqPreset {
        id: "treble",
        name: "Treble",
        desc: "Agudos e detalhes",
        gains: [0.0, 0.0, 0.0, 0.0, 0.5, 1.5, 2.5, 4.0, 5.0, 6.0],
    },
    EqPreset {
        id: "rock",
        name: "Rock",
        desc: "Rock e metal",
        gains: [4.5, 3.5, 2.5, 0.5, -1.0, 1.0, 2.5, 3.5, 4.0, 3.0],
    },
    EqPreset {
        id: "pop",
        name: "Pop",
        desc: "Pop e MPB",
        gains: [1.0, 2.0, 3.0, 3.0, 1.0, 0.0, 1.0, 2.0, 3.0, 2.0],
    },
    EqPreset {
        id: "electronic",
        name: "Eletrônico",
        desc: "Eletrônica e dance",
        gains: [5.0, 4.0, 1.0, 0.0, -1.0, 1.0, 2.0, 4.0, 5.0, 4.0],
    },
    EqPreset {
        id: "classical",
        name: "Clássico",
        desc: "Orquestra e acústico",
        gains: [3.0, 2.0, 1.0, 0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 3.0],
    },
];

pub const EQ_FREQS: [f32; 10] = [31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];

pub fn preset_by_id(id: &str) -> &'static EqPreset {
    EQ_PRESETS
        .iter()
        .find(|p| p.id == id)
        .unwrap_or(&EQ_PRESETS[0])
}

/* ------------------------------------------------------------------ */
/* Cava visualizer                                                    */
/* ------------------------------------------------------------------ */

const CAVA_BARS: usize = 32;

pub fn cava_config_path() -> std::path::PathBuf {
    config_dir().join("cava.conf")
}

pub fn ensure_cava_config() {
    let path = cava_config_path();
    if path.exists() {
        return;
    }
    let dir = config_dir();
    let _ = fs::create_dir_all(&dir);
    let cfg = format!(
        "[general]\nframerate = 30\nbars = {CAVA_BARS}\nautosens = 1\nsensitivity = 110\nlower_cutoff_freq = 40\nhigher_cutoff_freq = 16000\n\n[input]\nmethod = pipewire\nsource = auto\n\n[output]\nmethod = raw\nraw_target = /dev/stdout\ndata_format = ascii\nchannels = mono\nbar_delimiter = 59\nascii_max_range = 100\n"
    );
    let _ = fs::write(path, cfg);
}

pub struct CavaHandle {
    desired: Arc<AtomicBool>,
    bars: Arc<Mutex<Vec<f32>>>,
    generation: Arc<AtomicU64>,
}

impl CavaHandle {
    pub fn set_active(&self, active: bool) {
        self.desired.store(active, Ordering::Relaxed);
    }

    pub fn active(&self) -> bool {
        self.desired.load(Ordering::Relaxed)
    }

    pub fn bars(&self) -> Vec<f32> {
        self.bars.lock().map(|g| g.clone()).unwrap_or_else(|_| vec![0.0; CAVA_BARS])
    }

    pub fn snapshot(&self) -> (Vec<f32>, u64) {
        (self.bars(), self.generation.load(Ordering::Relaxed))
    }
}

pub fn spawn_cava() -> CavaHandle {
    ensure_cava_config();
    let desired = Arc::new(AtomicBool::new(false));
    let bars = Arc::new(Mutex::new(vec![0.0f32; CAVA_BARS]));
    let generation = Arc::new(AtomicU64::new(0));
    let d = desired.clone();
    let b = bars.clone();
    let g = generation.clone();
    thread::Builder::new()
        .name("cava".into())
        .spawn(move || cava_worker(d, b, g))
        .ok();
    CavaHandle { desired, bars, generation }
}

fn cava_worker(desired: Arc<AtomicBool>, bars: Arc<Mutex<Vec<f32>>>, generation: Arc<AtomicU64>) {
    let mut child: Option<Child> = None;
    let mut cooldown_until = Instant::now();
    loop {
        let want = desired.load(Ordering::Relaxed);
        if want && child.is_none() && Instant::now() >= cooldown_until {
            let cfg = cava_config_path();
            match Command::new("cava")
                .arg("-p")
                .arg(&cfg)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(mut c) => {
                    let gid = generation.fetch_add(1, Ordering::Relaxed) + 1;
                    if let Some(stdout) = c.stdout.take() {
                        let b = bars.clone();
                        let g = generation.clone();
                        thread::spawn(move || {
                            let reader = BufReader::new(stdout);
                            for line in reader.lines() {
                                let Ok(line) = line else { break };
                                if g.load(Ordering::Relaxed) != gid {
                                    break;
                                }
                                let mut vals: Vec<f32> = line
                                    .split(';')
                                    .filter_map(|s| s.trim().parse::<f32>().ok())
                                    .collect();
                                if vals.is_empty() {
                                    continue;
                                }
                                let max = vals.iter().cloned().fold(0.0f32, f32::max);
                                if max > 1.5 {
                                    for v in &mut vals {
                                        *v = (*v / 100.0).clamp(0.0, 1.0);
                                    }
                                } else {
                                    for v in &mut vals {
                                        *v = v.clamp(0.0, 1.0);
                                    }
                                }
                                vals.resize(CAVA_BARS, 0.0);
                                if let Ok(mut g) = b.lock() {
                                    *g = vals;
                                }
                            }
                        });
                    }
                    child = Some(c);
                }
                Err(_) => {
                    cooldown_until = Instant::now() + Duration::from_secs(3);
                }
            }
        }
        if !want && child.is_some() {
            generation.fetch_add(1, Ordering::Relaxed);
            if let Some(mut c) = child.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            if let Ok(mut b) = bars.lock() {
                for v in b.iter_mut() {
                    *v = 0.0;
                }
            }
        }
        if let Some(c) = child.as_mut() {
            if let Ok(Some(_)) = c.try_wait() {
                child = None;
                generation.fetch_add(1, Ordering::Relaxed);
                cooldown_until = Instant::now() + Duration::from_millis(700);
                if let Ok(mut b) = bars.lock() {
                    for v in b.iter_mut() {
                        *v = 0.0;
                    }
                }
            }
        }
        thread::sleep(Duration::from_millis(60));
    }
}

/* ------------------------------------------------------------------ */
/* PipeWire filter-chain equalizer                                    */
/* ------------------------------------------------------------------ */

pub const VIRTUAL_SINK: &str = "effect_input.infiniteeq";

fn eq_state_path() -> std::path::PathBuf {
    cache_dir().join("eq-state.json")
}

fn eq_log_path() -> std::path::PathBuf {
    cache_dir().join("eq-pipewire.log")
}

fn default_sink() -> Option<String> {
    let out = Command::new("pactl").args(["get-default-sink"]).output().ok()?;
    if out.status.success() {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

fn set_default_sink(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    Command::new("pactl")
        .args(["set-default-sink", name])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn filter_chain_args(gains: &[f32; 10]) -> String {
    let mut nodes = String::new();
    let mut links = String::new();
    for (i, gain) in gains.iter().enumerate() {
        let (label, freq, q) = if i == 0 {
            ("bq_lowshelf", 80.0, 0.7)
        } else if i == 9 {
            ("bq_highshelf", 8000.0, 0.7)
        } else {
            ("bq_peaking", EQ_FREQS[i], 1.0)
        };
        nodes.push_str(&format!(
            "{{ type = builtin name = eq_{i} label = {label} control = {{ \"Freq\" = {freq:.1} \"Q\" = {q:.2} \"Gain\" = {gain:.2} }} }} "
        ));
        if i > 0 {
            links.push_str(&format!(
                "{{ output = \"eq_{}:Out\" input = \"eq_{i}:In\" }} ",
                i - 1
            ));
        }
    }
    format!(
        "{{ node.description = \"Infinite EQ\" media.name = \"Infinite EQ\" filter.graph = {{ nodes = [ {nodes}] links = [ {links}] }} audio.channels = 2 audio.position = [ FL FR ] capture.props = {{ node.name = \"{VIRTUAL_SINK}\" media.class = Audio/Sink node.description = \"Infinite EQ\" }} playback.props = {{ node.name = \"effect_output.infiniteeq\" node.passive = true }} }}"
    )
}

pub struct EqController {
    child: Option<Child>,
    prev_sink: String,
    pub enabled: bool,
    pub preset: String,
    pub status: String,
}

impl EqController {
    pub fn load_from_config(cfg: &Config) -> Self {
        let mut ctrl = Self {
            child: None,
            prev_sink: String::new(),
            enabled: false,
            preset: cfg.music.equalizer_preset.clone(),
            status: String::new(),
        };
        // Clean up state left by a previous crashed session.  The pw-cli
        // child dies with the old shell, so the virtual sink is already gone;
        // just restore the default sink if it still points at it.
        if let Ok(text) = fs::read_to_string(eq_state_path()) {
            let prev = crate::config::read_kv_map(&eq_state_path())
                .get("prev_sink")
                .cloned()
                .unwrap_or_default();
            if default_sink().as_deref() == Some(VIRTUAL_SINK) && !prev.is_empty() {
                set_default_sink(&prev);
            }
            let _ = text;
            let _ = fs::remove_file(eq_state_path());
        }
        if cfg.music.eq_enabled {
            if let Err(e) = ctrl.enable(&cfg.music.equalizer_preset) {
                ctrl.status = e;
            }
        }
        ctrl
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled && self.child.is_some()
    }

    fn write_state(&self) {
        let dir = cache_dir();
        let _ = fs::create_dir_all(&dir);
        let _ = fs::write(
            eq_state_path(),
            format!("prev_sink={}\n", self.prev_sink.replace('\n', "")),
        );
    }

    pub fn enable(&mut self, preset_id: &str) -> Result<(), String> {
        if crate::system::which("pw-cli").is_none() || crate::system::which("pactl").is_none() {
            return Err("Equalizer requer PipeWire (pw-cli e pactl)".into());
        }
        let preset = preset_by_id(preset_id);
        self.preset = preset.id.to_string();
        self.disable_internal(true);
        if self.prev_sink.is_empty() {
            self.prev_sink = default_sink().unwrap_or_default();
            if self.prev_sink == VIRTUAL_SINK {
                self.prev_sink.clear();
            }
        }
        let args = filter_chain_args(&preset.gains);
        let dir = cache_dir();
        let _ = fs::create_dir_all(&dir);
        let log = fs::File::create(eq_log_path()).map_err(|e| e.to_string())?;
        let err = log.try_clone().map_err(|e| e.to_string())?;
        let mut child = Command::new("pw-cli")
            .stdin(Stdio::piped())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(err))
            .spawn()
            .map_err(|e| format!("pw-cli: {e}"))?;
        let load_line = format!("load-module libpipewire-module-filter-chain {args}\n");
        if let Some(stdin) = child.stdin.as_mut() {
            stdin.write_all(load_line.as_bytes()).map_err(|e| e.to_string())?;
            let _ = stdin.flush();
        }
        self.child = Some(child);
        self.write_state();
        // Wait for the virtual sink to show up so callers can rely on it.
        let mut ready = false;
        for _ in 0..15 {
            thread::sleep(Duration::from_millis(80));
            if let Ok(out) = Command::new("pactl").args(["list", "short", "sinks"]).output() {
                let s = String::from_utf8_lossy(&out.stdout);
                if s.contains(VIRTUAL_SINK) {
                    ready = true;
                    break;
                }
            }
        }
        if !ready {
            self.disable_internal(false);
            return Err("PipeWire não criou o filtro de equalização".into());
        }
        if !set_default_sink(VIRTUAL_SINK) {
            self.disable_internal(false);
            return Err("Não foi possível redirecionar a saída para o equalizer".into());
        }
        self.enabled = true;
        self.status = format!("Equalizer ativo: {}", preset.name);
        Ok(())
    }

    pub fn set_preset(&mut self, preset_id: &str) -> Result<(), String> {
        let preset = preset_by_id(preset_id);
        self.preset = preset.id.to_string();
        if self.enabled || self.child.is_some() {
            self.enable(preset.id)
        } else {
            Ok(())
        }
    }

    fn disable_internal(&mut self, restore: bool) {
        if let Some(mut c) = self.child.take() {
            // Closing stdin makes pw-cli exit, destroying the module.
            drop(c.stdin.take());
            let deadline = Instant::now() + Duration::from_millis(400);
            loop {
                match c.try_wait() {
                    Ok(Some(_)) => break,
                    _ => {
                        if Instant::now() >= deadline {
                            let _ = c.kill();
                            let _ = c.wait();
                            break;
                        }
                        thread::sleep(Duration::from_millis(20));
                    }
                }
            }
        }
        let prev = self.prev_sink.clone();
        if restore && !prev.is_empty() && default_sink().as_deref() == Some(VIRTUAL_SINK) {
            set_default_sink(&prev);
        }
        self.enabled = false;
    }

    pub fn disable(&mut self) {
        self.disable_internal(true);
        let _ = fs::remove_file(eq_state_path());
        self.status = "Equalizer desativado".into();
        self.prev_sink.clear();
    }

    pub fn toggle(&mut self, preset_id: &str) -> Result<(), String> {
        if self.is_enabled() {
            self.disable();
            Ok(())
        } else {
            self.enable(preset_id)
        }
    }
}

impl Drop for EqController {
    fn drop(&mut self) {
        self.disable_internal(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_lookup() {
        assert_eq!(preset_by_id("bass").id, "bass");
        assert_eq!(preset_by_id("missing").id, "flat");
        assert_eq!(EQ_PRESETS.len(), 8);
    }

    #[test]
    fn filter_args_contains_bands() {
        let s = filter_chain_args(&preset_by_id("bass").gains);
        assert!(s.contains("eq_0"));
        assert!(s.contains("eq_9"));
        assert!(s.contains(VIRTUAL_SINK));
    }
}
