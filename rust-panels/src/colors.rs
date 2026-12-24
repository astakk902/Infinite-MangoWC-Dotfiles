use std::collections::HashMap;
use std::path::Path;

use tiny_skia::Color;

/// Palette parsed from the matugen generated `Colors.js` files.
///
/// Those files store colors as `#AARRGGBB` (Qt order), so the alpha comes
/// first when eight digits are present.
#[derive(Clone, Default)]
pub struct Palette {
    map: HashMap<String, Color>,
}

impl Palette {
    pub fn load(path: &Path) -> Self {
        let mut map = HashMap::new();
        if let Ok(text) = std::fs::read_to_string(path) {
            for line in text.lines() {
                let line = line.trim();
                if line.starts_with("//") || !line.contains('=') {
                    continue;
                }
                let Some((name, value)) = line.split_once('=') else {
                    continue;
                };
                let name = name.trim().trim_start_matches("var ").trim();
                let value = value.trim().trim_end_matches(';').trim();
                let value = value.trim_matches('"');
                if let Some(color) = parse_hex(value) {
                    map.insert(name.to_string(), color);
                }
            }
        }
        Self { map }
    }

    pub fn color(&self, name: &str, fallback: u32) -> Color {
        self.map
            .get(name)
            .copied()
            .unwrap_or_else(|| parse_hex(&format!("{fallback:08x}")).unwrap_or(Color::BLACK))
    }
}

/// Parses `#RRGGBB` or `#AARRGGBB` into a tiny-skia color.
pub fn parse_hex(value: &str) -> Option<Color> {
    let value = value.trim().trim_start_matches('#');
    let n = u32::from_str_radix(value, 16).ok()?;
    match value.len() {
        6 => Some(Color::from_rgba8(
            (n >> 16) as u8,
            (n >> 8) as u8,
            n as u8,
            255,
        )),
        8 => Some(Color::from_rgba8(
            (n >> 16) as u8,
            (n >> 8) as u8,
            n as u8,
            (n >> 24) as u8,
        )),
        _ => None,
    }
}
