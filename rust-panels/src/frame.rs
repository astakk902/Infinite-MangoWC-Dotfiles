//! Decorative frame strips around the screen edges for bar mode "frame".

use crate::core::{Core, RevWatch};
use crate::draw::{fill_round_rect, Painter};
use crate::palette::ShellPalette;
use crate::ui::with_alpha_value;
use sctk::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tiny_skia::Pixmap;

pub const THICKNESS: u32 = 5;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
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
        let base = with_alpha_value(pal.primary(), 0.62);
        let highlight = with_alpha_value(pal.tertiary(), 0.5);
        let _ = painter;
        match self.edge {
            Edge::Top | Edge::Bottom => {
                fill_round_rect(pm, 0.0, 0.0, w, h, 0.0, base);
                // Brighter center fade via three segments.
                let seg = w / 6.0;
                fill_round_rect(pm, seg, 0.0, seg * 4.0, h, 0.0, highlight);
                fill_round_rect(pm, seg * 2.0, 0.0, seg * 2.0, h, 0.0, with_alpha_value(pal.primary(), 0.85));
            }
            Edge::Left | Edge::Right => {
                fill_round_rect(pm, 0.0, 0.0, w, h, 0.0, base);
                let seg = h / 6.0;
                fill_round_rect(pm, 0.0, seg, w, seg * 4.0, 0.0, highlight);
                fill_round_rect(pm, 0.0, seg * 2.0, w, seg * 2.0, 0.0, with_alpha_value(pal.primary(), 0.85));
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
