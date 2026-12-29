//! Decorative frame strips around the screen edges for bar mode "frame".

use crate::core::{Core, RevWatch};
use crate::draw::Painter;
use crate::palette::ShellPalette;
use sctk::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tiny_skia::Pixmap;

pub const THICKNESS: u32 = 5;
/// Corner cut of the screen frame strips (concave style).
pub const FRAME_CORNER: f32 = 14.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

/// Writes one pixel of a frame strip in `pal.primary` with the given alpha.
fn set_frame_pixel(
    data: &mut [u8],
    wd: usize,
    x: usize,
    y: usize,
    pal: &ShellPalette,
    a: f32,
) {
    let i = (y * wd + x) * 4;
    let c = pal.primary();
    let av = a.clamp(0.0, 1.0);
    data[i] = (c.red() * av).round() as u8;
    data[i + 1] = (c.green() * av).round() as u8;
    data[i + 2] = (c.blue() * av).round() as u8;
    data[i + 3] = (av * 255.0).round() as u8;
}

pub struct FrameApp {
    core: Arc<Core>,
    stop: Arc<AtomicBool>,
    edge: Edge,
    pal: ShellPalette,
    watch: RevWatch,
}

impl FrameApp {
    pub fn new(core: Arc<Core>, stop: Arc<AtomicBool>, edge: Edge) -> Self {
        let pal = core.palette();
        Self { core, stop, edge, pal, watch: RevWatch::default() }
    }
}

impl crate::shell::App for FrameApp {
    fn draw(&mut self, painter: &mut Painter, pm: &mut Pixmap) {
        let pal = &self.pal;
        let w = pm.width() as f32;
        let h = pm.height() as f32;
        let _ = painter;
        let t = THICKNESS as f32;
        let r = FRAME_CORNER;
        let wd = pm.width() as usize;
        let data = pm.data_mut();
        match self.edge {
            Edge::Top | Edge::Bottom => {
                for y in 0..THICKNESS as usize {
                    for x in 0..wd {
                        let xv = x as f32;
                        if xv < r || (wd as f32 - xv) < r {
                            continue;
                        }
                        let f = if self.edge == Edge::Top {
                            (y as f32 + 0.5) / t
                        } else {
                            ((h - y as f32) + 0.5) / t
                        };
                        let a = 0.55 + (0.04 - 0.55) * f;
                        set_frame_pixel(data, wd, x, y, pal, a);
                    }
                }
            }
            Edge::Left | Edge::Right => {
                for x in 0..THICKNESS as usize {
                    for y in 0..h as usize {
                        let yv = y as f32;
                        if yv < r || (h - yv) < r {
                            continue;
                        }
                        let f = if self.edge == Edge::Left {
                            (x as f32 + 0.5) / t
                        } else {
                            ((w - x as f32) + 0.5) / t
                        };
                        let a = 0.55 + (0.04 - 0.55) * f;
                        set_frame_pixel(data, wd, x, y, pal, a);
                    }
                }
            }
        }
    }

    fn poll(&mut self) -> bool {
        if self.watch.changed(&self.core) {
            self.pal = self.core.palette();
            return true;
        }
        false
    }

    fn visible(&self) -> bool {
        let cfg = self.core.cfg();
        cfg.bar.mode == "frame" && !self.core.quitting()
    }

    fn wants_exit(&self) -> bool {
        if self.stop.load(Ordering::Relaxed) || self.core.quitting() {
            return true;
        }
        self.core.cfg.lock().map(|c| c.bar.mode != "frame").unwrap_or(true)
    }
}

pub fn spawn(core: Arc<Core>, stop: Arc<AtomicBool>, edge: Edge) -> std::thread::JoinHandle<()> {
    let app = FrameApp::new(core, stop, edge);
    let opts = match edge {
        Edge::Top => crate::shell::LayerOptions {
            namespace: "infinite-shell-frame-top",
            width: 0,
            height: THICKNESS,
            anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
            layer: Layer::Top,
            margin_top: 0,
            margin_right: 0,
            margin_bottom: 0,
            margin_left: 0,
            keyboard: KeyboardInteractivity::None,
            exclusive_zone: 0,
        },
        Edge::Bottom => crate::shell::LayerOptions {
            namespace: "infinite-shell-frame-bottom",
            width: 0,
            height: THICKNESS,
            anchor: Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
            layer: Layer::Top,
            margin_top: 0,
            margin_right: 0,
            margin_bottom: 0,
            margin_left: 0,
            keyboard: KeyboardInteractivity::None,
            exclusive_zone: 0,
        },
        Edge::Left => crate::shell::LayerOptions {
            namespace: "infinite-shell-frame-left",
            width: THICKNESS,
            height: 0,
            anchor: Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM,
            layer: Layer::Top,
            margin_top: 0,
            margin_right: 0,
            margin_bottom: 0,
            margin_left: 0,
            keyboard: KeyboardInteractivity::None,
            exclusive_zone: 0,
        },
        Edge::Right => crate::shell::LayerOptions {
            namespace: "infinite-shell-frame-right",
            width: THICKNESS,
            height: 0,
            anchor: Anchor::RIGHT | Anchor::TOP | Anchor::BOTTOM,
            layer: Layer::Top,
            margin_top: 0,
            margin_right: 0,
            margin_bottom: 0,
            margin_left: 0,
            keyboard: KeyboardInteractivity::None,
            exclusive_zone: 0,
        },
    };
    std::thread::Builder::new()
        .name(format!("frame-{edge:?}").to_lowercase())
        .spawn(move || {
            if let Err(e) = crate::shell::run(Box::new(app), opts) {
                eprintln!("infinite-shell frame: {e}");
            }
        })
        .expect("spawn frame thread")
}
