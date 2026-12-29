//! Synced lyrics via LRCLIB with local cache and async fetching.

use crate::config::cache_dir;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

#[derive(Clone, Debug, Default)]
pub struct LyricLine {
    pub time_us: i64,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct Lyrics {
    pub key: String,
    pub synced: bool,
    pub lines: Vec<LyricLine>,
    pub plain: Vec<String>,
    pub loading: bool,
    pub error: Option<String>,
    pub instrumental: bool,
}

impl Lyrics {
    /// Returns `(index, current, next)` for the line active at `pos_us`.
    pub fn current(&self, pos_us: i64) -> Option<(usize, &LyricLine, Option<&LyricLine>)> {
        if self.lines.is_empty() {
            return None;
        }
        let mut idx: Option<usize> = None;
        for (i, l) in self.lines.iter().enumerate() {
            if l.time_us <= pos_us + 150_000 {
                idx = Some(i);
            } else {
                break;
            }
        }
        let idx = idx?;
        let next = self.lines.get(idx + 1);
        Some((idx, &self.lines[idx], next))
    }

    pub fn current_text(&self, pos_us: i64) -> Option<&str> {
        let (_, cur, _) = self.current(pos_us)?;
        Some(cur.text.as_str())
    }

    pub fn prev_line(&self, pos: usize) -> Option<&str> {
        if pos == 0 { None } else { self.lines.get(pos - 1).map(|l| l.text.as_str()) }
    }
}

#[derive(Clone)]
struct Request {
    key: String,
    title: String,
    artist: String,
    album: String,
    duration_secs: i64,
}

#[derive(Clone)]
struct Response {
    key: String,
    result: Result<Fetched, String>,
}

#[derive(Clone)]
struct Fetched {
    synced: bool,
    lines: Vec<LyricLine>,
    plain: Vec<String>,
    instrumental: bool,
}

pub struct LyricsClient {
    tx: Sender<Request>,
    rx: Receiver<Response>,
}

impl LyricsClient {
    pub fn new() -> Self {
        let (tx, req_rx) = mpsc::channel::<Request>();
        let (res_tx, rx) = mpsc::channel::<Response>();
        thread::Builder::new()
            .name("lyrics".into())
            .spawn(move || {
                while let Ok(req) = req_rx.recv() {
                    let result = fetch_lyrics(&req);
                    if res_tx.send(Response { key: req.key, result }).is_err() {
                        break;
                    }
                }
            })
            .ok();
        Self { tx, rx }
    }

    pub fn request(&self, key: &str, title: &str, artist: &str, album: &str, duration_secs: i64) {
        let _ = self.tx.send(Request {
            key: key.to_string(),
            title: title.to_string(),
            artist: artist.to_string(),
            album: album.to_string(),
            duration_secs: duration_secs.max(0),
        });
    }

    pub fn poll(&self) -> Option<Lyrics> {
        let res = self.rx.try_recv().ok()?;
        let mut l = Lyrics { key: res.key, ..Default::default() };
        match res.result {
            Ok(f) => {
                l.synced = f.synced;
                l.lines = f.lines;
                l.plain = f.plain;
                l.instrumental = f.instrumental;
            }
            Err(e) => l.error = Some(e),
        }
        Some(l)
    }
}

fn cache_path(key: &str) -> PathBuf {
    let mut h: u64 = 1469598103934665603;
    for b in key.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    cache_dir().join("lyrics").join(format!("{h:016x}.json"))
}

fn fetch_lyrics(req: &Request) -> Result<Fetched, String> {
    let path = cache_path(&req.key);
    if let Ok(text) = fs::read_to_string(&path) {
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            if let Some(f) = parsed_from_value(&v) {
                return Ok(f);
            }
        }
    }
    if req.title.trim().is_empty() {
        return Err("sem título".into());
    }
    let base = "https://lrclib.net/api";
    // Try exact /get first.
    let mut cmd = Command::new("curl");
    cmd.args(["-fsS", "--max-time", "8", "-A", "InfiniteShell/1.0", "--get", &format!("{base}/get")]);
    cmd.args(["--data-urlencode", &format!("track_name={}", req.title)]);
    cmd.args(["--data-urlencode", &format!("artist_name={}", req.artist)]);
    if !req.album.is_empty() {
        cmd.args(["--data-urlencode", &format!("album_name={}", req.album)]);
    }
    if req.duration_secs > 0 {
        cmd.args(["--data-urlencode", &format!("duration={}", req.duration_secs)]);
    }
    let out = cmd.output().map_err(|e| format!("curl: {e}"))?;
    let mut value: Option<Value> = None;
    if out.status.success() {
        if let Ok(v) = serde_json::from_slice::<Value>(&out.stdout) {
            value = Some(v);
        }
    }
    // Fallback to /search when exact match fails.
    if value.as_ref().and_then(parsed_from_value).is_none() {
        let mut cmd = Command::new("curl");
        cmd.args(["-fsS", "--max-time", "8", "-A", "InfiniteShell/1.0", "--get", &format!("{base}/search")]);
        cmd.args(["--data-urlencode", &format!("track_name={}", req.title)]);
        cmd.args(["--data-urlencode", &format!("artist_name={}", req.artist)]);
        if let Ok(o) = cmd.output() {
            if o.status.success() {
                if let Ok(Value::Array(arr)) = serde_json::from_slice::<Value>(&o.stdout) {
                    for item in arr {
                        if let Some(f) = parsed_from_value(&item) {
                            if f.synced || !f.plain.is_empty() {
                                save_cache(&path, &item);
                                return Ok(f);
                            }
                        }
                    }
                }
            }
        }
    }
    let Some(v) = value else {
        return Err("letra não encontrada".into());
    };
    let Some(f) = parsed_from_value(&v) else {
        return Err("letra não encontrada".into());
    };
    save_cache(&path, &v);
    Ok(f)
}

fn save_cache(path: &PathBuf, value: &Value) {
    if let Some(p) = path.parent() {
        let _ = fs::create_dir_all(p);
    }
    if let Ok(s) = serde_json::to_string(value) {
        let _ = fs::write(path, s);
    }
}

fn parsed_from_value(v: &Value) -> Option<Fetched> {
    if v.get("instrumental").and_then(|x| x.as_bool()).unwrap_or(false) {
        return Some(Fetched { synced: false, lines: Vec::new(), plain: Vec::new(), instrumental: true });
    }
    let synced = v.get("syncedLyrics").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let plain = v.get("plainLyrics").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    if synced.is_empty() && plain.is_empty() {
        return None;
    }
    if !synced.is_empty() {
        let lines = parse_lrc(&synced);
        if !lines.is_empty() {
            return Some(Fetched { synced: true, lines, plain: Vec::new(), instrumental: false });
        }
    }
    let plain_lines: Vec<String> = plain
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    if plain_lines.is_empty() {
        None
    } else {
        Some(Fetched { synced: false, lines: Vec::new(), plain: plain_lines, instrumental: false })
    }
}

pub fn parse_lrc(text: &str) -> Vec<LyricLine> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut times: Vec<i64> = Vec::new();
        while rest.starts_with('[') {
            if let Some(end) = rest.find(']') {
                let tag = &rest[1..end];
                if let Some(t) = parse_time_tag(tag) {
                    times.push(t);
                }
                rest = rest[end + 1..].trim_start();
            } else {
                break;
            }
        }
        if times.is_empty() {
            continue;
        }
        // Strip enhanced LRC word timestamps and simple HTML-ish tags.
        let clean = strip_tags(rest);
        for t in times {
            out.push(LyricLine { time_us: t, text: clean.clone() });
        }
    }
    out.sort_by_key(|l| l.time_us);
    // Remove exact duplicate timestamps (e.g. translations kept as second line)
    out.dedup_by(|a, b| a.time_us == b.time_us && a.text == b.text);
    out
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in s.chars() {
        if ch == '<' {
            in_tag = true;
        } else if ch == '>' {
            in_tag = false;
        } else if !in_tag {
            out.push(ch);
        }
    }
    out.trim().to_string()
}

fn parse_time_tag(tag: &str) -> Option<i64> {
    // Only accept numeric timestamps; metadata tags like ar:, ti: are ignored.
    let (m, rest) = tag.split_once(':')?;
    let m: i64 = m.trim().parse().ok()?;
    let (s, frac) = match rest.split_once('.') {
        Some((s, f)) => (s, f),
        None => match rest.split_once(':') {
            // [hh:mm:ss] uncommon; not used by LRCLIB
            Some(_) => return None,
            None => (rest, ""),
        },
    };
    let s: i64 = s.trim().parse().ok()?;
    let mut f = frac.trim().to_string();
    if f.is_empty() {
        f = "0".into();
    }
    while f.len() < 3 {
        f.push('0');
    }
    let ms: i64 = f[..3].parse().ok()?;
    Some((m * 60 + s) * 1_000_000 + ms * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multiple_timestamps_and_ignores_metadata() {
        let lrc = "[ar:Foo]\n[00:01.00][00:10.50] Hello <00:02.00>world\n[00:05.25] Line two\n";
        let lines = parse_lrc(lrc);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].time_us, 1_000_000);
        assert_eq!(lines[0].text, "Hello world");
        assert_eq!(lines[1].time_us, 5_250_000);
        assert_eq!(lines[2].time_us, 10_500_000);
    }

    #[test]
    fn current_line_lookup() {
        let l = Lyrics {
            synced: true,
            lines: vec![
                LyricLine { time_us: 1_000_000, text: "a".into() },
                LyricLine { time_us: 5_000_000, text: "b".into() },
            ],
            ..Default::default()
        };
        assert_eq!(l.current_text(0), None);
        assert_eq!(l.current_text(2_000_000), Some("a"));
        assert_eq!(l.current_text(6_000_000), Some("b"));
    }
}
