//! Minimal ANSI/termios TUI for the installer (no extra crates).

use super::catalog::{self, AppDef};
use super::detect::EnvInfo;
use super::exec::{self, ExecOutcome, Progress};
use super::plan::{self, Plan, Selection};
use std::collections::VecDeque;
use std::io::Write;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[38;5;245m";
const ACCENT: &str = "\x1b[38;5;117m";
const ACCENT_BG: &str = "\x1b[48;5;24m\x1b[38;5;231m";
const GREEN: &str = "\x1b[38;5;114m";
const YELLOW: &str = "\x1b[38;5;221m";
const RED: &str = "\x1b[38;5;203m";
const MUTED: &str = "\x1b[38;5;242m";
const SELECT_BG: &str = "\x1b[48;5;237m";
const WHITE: &str = "\x1b[38;5;255m";

struct RawTerm {
    orig: libc::termios,
}

impl RawTerm {
    fn enable() -> Option<Self> {
        if unsafe { libc::isatty(0) != 1 || libc::isatty(1) != 1 } {
            return None;
        }
        let mut term: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(0, &mut term) } != 0 {
            return None;
        }
        let orig = term;
        unsafe { libc::cfmakeraw(&mut term) };
        if unsafe { libc::tcsetattr(0, libc::TCSANOW, &term) } != 0 {
            return None;
        }
        let mut out = std::io::stdout();
        let _ = out.write_all(b"\x1b[?1049h\x1b[?25l\x1b[2J\x1b[H");
        let _ = out.flush();
        Some(Self { orig })
    }
}

impl Drop for RawTerm {
    fn drop(&mut self) {
        unsafe {
            libc::tcsetattr(0, libc::TCSANOW, &self.orig);
        }
        let mut out = std::io::stdout();
        let _ = out.write_all(b"\x1b[0m\x1b[?25h\x1b[?1049l");
        let _ = out.flush();
    }
}

fn term_size() -> (usize, usize) {
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut ws) };
    if rc == 0 && ws.ws_col > 0 && ws.ws_row > 0 {
        (ws.ws_col as usize, ws.ws_row as usize)
    } else {
        (100, 30)
    }
}

#[derive(Clone, Debug)]
enum Key {
    Up,
    Down,
    Left,
    Right,
    PgUp,
    PgDn,
    Home,
    End,
    Tab,
    BackTab,
    Enter,
    Esc,
    Backspace,
    Char(char),
    CtrlC,
}

fn read_keys(timeout_ms: i32) -> Vec<Key> {
    let mut pfd = libc::pollfd {
        fd: 0,
        events: libc::POLLIN,
        revents: 0,
    };
    let rc = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
    if rc <= 0 || (pfd.revents & libc::POLLIN) == 0 {
        return Vec::new();
    }
    let mut buf = [0u8; 128];
    let n = unsafe { libc::read(0, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
    if n <= 0 {
        return Vec::new();
    }
    let mut len = n as usize;
    // Escape sequences (arrows, Fn keys) can arrive fragmented; if the chunk
    // ends in the middle of a sequence, poll briefly for the remaining bytes.
    if buf[0] == 0x1b && len < 8 {
        let end = Instant::now() + Duration::from_millis(12);
        while len < buf.len() && Instant::now() < end {
            let remaining = end.saturating_duration_since(Instant::now()).as_millis() as i32;
            let mut p2 = libc::pollfd {
                fd: 0,
                events: libc::POLLIN,
                revents: 0,
            };
            let r2 = unsafe { libc::poll(&mut p2, 1, remaining.max(1)) };
            if r2 <= 0 || (p2.revents & libc::POLLIN) == 0 {
                break;
            }
            let n2 = unsafe {
                libc::read(
                    0,
                    buf[len..].as_mut_ptr() as *mut libc::c_void,
                    buf.len() - len,
                )
            };
            if n2 <= 0 {
                break;
            }
            len += n2 as usize;
        }
    }
    parse_keys(&buf[..len])
}

fn parse_keys(bytes: &[u8]) -> Vec<Key> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == 0x1b {
            if i + 1 >= bytes.len() {
                out.push(Key::Esc);
                i += 1;
                continue;
            }
            let rest = &bytes[i..];
            let seq: &[(&[u8], Key)] = &[
                (b"\x1b[A", Key::Up),
                (b"\x1bOA", Key::Up),
                (b"\x1b[B", Key::Down),
                (b"\x1bOB", Key::Down),
                (b"\x1b[C", Key::Right),
                (b"\x1bOC", Key::Right),
                (b"\x1b[D", Key::Left),
                (b"\x1bOD", Key::Left),
                (b"\x1b[5~", Key::PgUp),
                (b"\x1b[6~", Key::PgDn),
                (b"\x1b[H", Key::Home),
                (b"\x1b[F", Key::End),
                (b"\x1b[1~", Key::Home),
                (b"\x1b[4~", Key::End),
                (b"\x1b[Z", Key::BackTab),
            ];
            let mut matched = 0usize;
            for (pat, key) in seq {
                if rest.starts_with(pat) {
                    out.push(key.clone());
                    matched = pat.len();
                    break;
                }
            }
            if matched > 0 {
                i += matched;
            } else if rest.len() >= 2 && matches!(rest[1], b'[' | b'O') {
                let mut j = 2;
                while j < rest.len() && !(0x40..=0x7e).contains(&rest[j]) {
                    j += 1;
                }
                i += (j + 1).min(rest.len());
            } else {
                i += 1;
            }
            continue;
        }
        match b {
            3 => {
                out.push(Key::CtrlC);
                i += 1;
            }
            b'\r' | b'\n' => {
                out.push(Key::Enter);
                i += 1;
            }
            b'\t' => {
                out.push(Key::Tab);
                i += 1;
            }
            0x7f | 0x08 => {
                out.push(Key::Backspace);
                i += 1;
            }
            c if c < 0x20 => {
                i += 1;
            }
            c if c < 0x80 => {
                out.push(Key::Char(c as char));
                i += 1;
            }
            _ => {
                let need = if b & 0xe0 == 0xc0 {
                    2
                } else if b & 0xf0 == 0xe0 {
                    3
                } else if b & 0xf8 == 0xf0 {
                    4
                } else {
                    1
                };
                if i + need <= bytes.len() {
                    if let Ok(s) = std::str::from_utf8(&bytes[i..i + need]) {
                        if let Some(ch) = s.chars().next() {
                            out.push(Key::Char(ch));
                        }
                    }
                    i += need;
                } else {
                    i += 1;
                }
            }
        }
    }
    out
}

fn vis_width(s: &str) -> usize {
    let mut w = 0usize;
    let mut in_esc = false;
    for ch in s.chars() {
        if in_esc {
            if ch.is_ascii_alphabetic() {
                in_esc = false;
            }
            continue;
        }
        if ch == '\x1b' {
            in_esc = true;
            continue;
        }
        w += 1;
    }
    w
}

fn fit_ansi(s: &str, width: usize) -> String {
    let mut out = String::new();
    let mut w = 0usize;
    let mut in_esc = false;
    for ch in s.chars() {
        if in_esc {
            out.push(ch);
            if ch.is_ascii_alphabetic() {
                in_esc = false;
            }
            continue;
        }
        if ch == '\x1b' {
            out.push(ch);
            in_esc = true;
            continue;
        }
        if w >= width {
            continue;
        }
        out.push(ch);
        w += 1;
    }
    if w >= width {
        out.push_str(RESET);
    }
    out
}

fn fit_plain(s: &str, width: usize) -> String {
    let mut out = String::new();
    for ch in s.chars().take(width) {
        out.push(ch);
    }
    out
}

fn pad_ansi(s: &str, width: usize) -> String {
    let w = vis_width(s);
    if w >= width {
        fit_ansi(s, width)
    } else {
        format!("{}{}", s, " ".repeat(width - w))
    }
}

#[derive(Clone)]
enum Item {
    App(&'static AppDef),
    Sys(SysOpt),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SysOpt {
    Helper,
    Udev,
    Service,
}

struct Tui {
    env: EnvInfo,
    sel: Selection,
    step: usize,
    cursor: usize,
    scroll: usize,
    plan: Option<Plan>,
    bin_dir: Option<PathBuf>,
    status: String,
    password: Option<String>,
    mode: Mode,
    exit_outcome: Option<ExecOutcome>,
}

enum Mode {
    Select,
    Password {
        input: String,
        error: String,
    },
    Running {
        rx: Receiver<Progress>,
        index: usize,
        total: usize,
        label: String,
        logs: VecDeque<String>,
        started: Instant,
    },
    Done(ExecOutcome),
}

impl Tui {
    fn new(env: EnvInfo, bin_dir: Option<PathBuf>) -> Self {
        Self {
            env,
            sel: Selection::new(),
            step: 0,
            cursor: 0,
            scroll: 0,
            plan: None,
            bin_dir,
            status: String::new(),
            password: None,
            mode: Mode::Select,
            exit_outcome: None,
        }
    }

    fn items_for_step(&self, step: usize) -> Vec<Item> {
        let mut out = Vec::new();
        match step {
            0 => {
                for g in catalog::GROUPS.iter().filter(|g| g.select_default) {
                    for a in catalog::apps_in_group(g.id) {
                        out.push(Item::App(a));
                    }
                }
            }
            1 => {
                out.push(Item::Sys(SysOpt::Helper));
                out.push(Item::Sys(SysOpt::Udev));
                out.push(Item::Sys(SysOpt::Service));
                for g in catalog::GROUPS.iter().filter(|g| !g.select_default) {
                    for a in catalog::apps_in_group(g.id) {
                        out.push(Item::App(a));
                    }
                }
            }
            _ => {}
        }
        out
    }

    fn invalidate(&mut self) {
        self.plan = None;
    }

    fn ensure_plan(&mut self) -> &Plan {
        if self.plan.is_none() {
            let p = plan::build_plan(&self.env, &self.sel, self.bin_dir.as_deref());
            self.plan = Some(p);
        }
        self.plan.as_ref().unwrap()
    }

    fn toggle_item(&mut self, item: &Item) {
        match item {
            Item::App(app) => {
                if self.sel.selected.contains(app.id) {
                    self.sel.selected.remove(app.id);
                } else {
                    self.sel.selected.insert(app.id.to_string());
                }
            }
            Item::Sys(opt) => match opt {
                SysOpt::Helper => self.sel.sys_helper = !self.sel.sys_helper,
                SysOpt::Udev => self.sel.sys_udev = !self.sel.sys_udev,
                SysOpt::Service => self.sel.sys_service = !self.sel.sys_service,
            },
        }
        self.invalidate();
    }

    fn set_default_item(&mut self, item: &Item) {
        if let Item::App(app) = item {
            let g = catalog::GROUPS
                .iter()
                .find(|g| g.id == app.group)
                .filter(|g| g.select_default);
            if let Some(g) = g {
                self.sel.set_default(g.id, app.id);
                self.status = format!("{} padrão: {}", g.title, app.name);
                self.invalidate();
            }
        }
    }

    fn start_password_or_run(&mut self) {
        let needs = self.ensure_plan().needs_sudo;
        if needs && !self.env.has_sudo && !self.env.is_root {
            self.status = "sudo não encontrado: instale sudo ou rode como root (ou desmarque as ações [root])".into();
            return;
        }
        if needs && self.password.is_none() {
            self.mode = Mode::Password {
                input: String::new(),
                error: String::new(),
            };
        } else {
            let pw = self.password.clone();
            self.start_execution(pw);
        }
    }

    fn start_execution(&mut self, password: Option<String>) {
        let plan = match self.plan.take() {
            Some(p) => p,
            None => plan::build_plan(&self.env, &self.sel, self.bin_dir.as_deref()),
        };
        let (tx, rx): (Sender<Progress>, Receiver<Progress>) = mpsc::channel();
        let bin_dir = self.bin_dir.clone();
        std::thread::spawn(move || {
            exec::execute(&plan, password, bin_dir.as_deref(), tx);
        });
        self.mode = Mode::Running {
            rx,
            index: 0,
            total: 0,
            label: "Preparando…".into(),
            logs: VecDeque::new(),
            started: Instant::now(),
        };
    }

    fn handle_select_key(&mut self, key: Key) -> bool {
        let items = self.items_for_step(self.step);
        match key {
            Key::Up | Key::Char('k') => {
                if self.step == 2 {
                    self.scroll = self.scroll.saturating_sub(1);
                } else {
                    self.cursor = self.cursor.saturating_sub(1);
                }
            }
            Key::Down | Key::Char('j') => {
                if self.step == 2 {
                    self.scroll = self.scroll.saturating_add(1);
                } else if !items.is_empty() {
                    self.cursor = (self.cursor + 1).min(items.len() - 1);
                }
            }
            Key::PgUp => {
                self.cursor = self.cursor.saturating_sub(8);
                if self.step == 2 {
                    self.scroll = self.scroll.saturating_sub(8);
                }
            }
            Key::PgDn => {
                if self.step < 2 && !items.is_empty() {
                    self.cursor = (self.cursor + 8).min(items.len() - 1);
                } else if self.step == 2 {
                    self.scroll = self.scroll.saturating_add(8);
                }
            }
            Key::Home => {
                if self.step < 2 {
                    self.cursor = 0;
                } else {
                    self.scroll = 0;
                }
            }
            Key::End => {
                if self.step < 2 && !items.is_empty() {
                    self.cursor = items.len() - 1;
                }
            }
            Key::Tab | Key::Right => {
                self.step = (self.step + 1) % 3;
                self.cursor = 0;
                self.scroll = 0;
            }
            Key::BackTab | Key::Left => {
                self.step = (self.step + 2) % 3;
                self.cursor = 0;
                self.scroll = 0;
            }
            Key::Char('1') => {
                self.step = 0;
                self.cursor = 0;
                self.scroll = 0;
            }
            Key::Char('2') => {
                self.step = 1;
                self.cursor = 0;
                self.scroll = 0;
            }
            Key::Char('3') => {
                self.step = 2;
                self.scroll = 0;
            }
            Key::Char(' ') => {
                if self.step < 2 {
                    if let Some(item) = items.get(self.cursor) {
                        self.toggle_item(item);
                    }
                }
            }
            Key::Enter => {
                if self.step < 2 {
                    if let Some(item) = items.get(self.cursor) {
                        self.toggle_item(item);
                    }
                } else {
                    self.start_password_or_run();
                }
            }
            Key::Char('i') | Key::Char('I') => {
                self.step = 2;
                self.scroll = 0;
            }
            Key::Char('d') | Key::Char('D') => {
                if self.step < 2 {
                    if let Some(item) = items.get(self.cursor) {
                        self.set_default_item(item);
                    }
                }
            }
            Key::Char('a') | Key::Char('A') => {
                if self.step < 2 {
                    for item in &items {
                        match item {
                            Item::App(app) => {
                                self.sel.selected.insert(app.id.to_string());
                            }
                            Item::Sys(opt) => match opt {
                                SysOpt::Helper => self.sel.sys_helper = true,
                                SysOpt::Udev => self.sel.sys_udev = true,
                                SysOpt::Service => self.sel.sys_service = true,
                            },
                        }
                    }
                    self.invalidate();
                }
            }
            Key::Char('n') | Key::Char('N') => {
                if self.step < 2 {
                    for item in &items {
                        if let Item::App(app) = item {
                            self.sel.selected.remove(app.id);
                        }
                    }
                    self.invalidate();
                }
            }
            Key::Char('q') | Key::Char('Q') | Key::Esc | Key::CtrlC => return true,
            _ => {}
        }
        false
    }

    fn handle_password_key(&mut self, key: Key) -> bool {
        let Mode::Password { input, error } = &mut self.mode else {
            return false;
        };
        match key {
            Key::CtrlC | Key::Esc => {
                self.mode = Mode::Select;
            }
            Key::Enter => {
                let pw = input.clone();
                if pw.is_empty() {
                    *error = "Digite a senha do sudo".into();
                    return false;
                }
                match exec::verify_sudo(&pw) {
                    Ok(()) => {
                        self.password = Some(pw);
                        self.mode = Mode::Select;
                        self.start_execution(self.password.clone());
                    }
                    Err(e) => {
                        input.clear();
                        *error = e;
                    }
                }
            }
            Key::Backspace => {
                input.pop();
                error.clear();
            }
            Key::Char(c) => {
                if !c.is_control() && input.chars().count() < 256 {
                    input.push(c);
                    error.clear();
                }
            }
            _ => {}
        }
        false
    }

    fn handle_running_progress(&mut self) -> bool {
        // Drain events from the worker; returns true when done.
        let mut done = false;
        let Mode::Running { rx, index, total, label, logs, .. } = &mut self.mode else {
            return false;
        };
        loop {
            match rx.try_recv() {
                Ok(Progress::Step { index: i, total: t, label: l }) => {
                    *index = i;
                    *total = t;
                    *label = l;
                }
                Ok(Progress::Line(l)) => {
                    if logs.len() >= 200 {
                        logs.pop_front();
                    }
                    logs.push_back(l);
                }
                Ok(Progress::Done(outcome)) => {
                    self.mode = Mode::Done(outcome);
                    done = true;
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    let outcome = ExecOutcome {
                        failures: vec!["processo de instalação encerrou inesperadamente".into()],
                        ..Default::default()
                    };
                    self.mode = Mode::Done(outcome);
                    done = true;
                    break;
                }
            }
        }
        let _ = done;
        matches!(self.mode, Mode::Done(_))
    }

    fn handle_key(&mut self, key: Key) -> Option<bool> {
        match &self.mode {
            Mode::Select => {
                if key_is_ctrlc(&key) {
                    return Some(true);
                }
                if self.handle_select_key(key) {
                    // q/Esc/Ctrl+C: sai do instalador sem executar nada.
                    return Some(true);
                }
                None
            }
            Mode::Password { .. } => {
                if self.handle_password_key(key) {
                    return Some(false);
                }
                None
            }
            Mode::Running { .. } => {
                if key_is_ctrlc(&key) {
                    // Do not kill package manager mid-transaction; ignore.
                    self.status = "Aguarde a etapa atual terminar para sair…".into();
                    // keep status shown in running screen via label? ignore
                }
                None
            }
            Mode::Done(_) => match key {
                Key::Enter | Key::Char('q') | Key::Char('Q') | Key::Esc => {
                    self.exit_outcome = match &self.mode {
                        Mode::Done(o) => Some(ExecOutcome {
                            failures: o.failures.clone(),
                            notes: o.notes.clone(),
                            completed: o.completed,
                        }),
                        _ => None,
                    };
                    return Some(true);
                }
                Key::CtrlC => {
                    self.exit_outcome = match &self.mode {
                        Mode::Done(o) => Some(ExecOutcome {
                            failures: o.failures.clone(),
                            notes: o.notes.clone(),
                            completed: o.completed,
                        }),
                        _ => None,
                    };
                    return Some(true);
                }
                _ => None,
            },
        }
    }

    fn draw_select(&mut self, w: usize, h: usize) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        // Header + tabs.
        let title = format!("{}INFINITE SHELL{}  instalador {}", BOLD, RESET, env!("CARGO_PKG_VERSION"));
        lines.push(format!(" {} {}", title, DIM));
        let tabs = ["1 Aplicativos", "2 Sistema e extras", "3 Resumo"];
        let mut tab_line = String::from(" ");
        for (i, t) in tabs.iter().enumerate() {
            if i == self.step {
                tab_line.push_str(&format!("{} {} {}  ", ACCENT_BG, t, RESET));
            } else {
                tab_line.push_str(&format!("{} {} {}  ", DIM, t, RESET));
            }
        }
        lines.push(tab_line);
        let env_line = format!(
            "{} {} · {} · {} · {} · libc {} · {}",
            DIM,
            self.env.distro_name,
            self.env.pkg.label(),
            self.env.init.label(),
            self.env.compositor,
            self.env.libc,
            RESET
        );
        lines.push(fit_ansi(&format!(" {env_line}"), w));
        lines.push(format!("{}", "─".repeat(w)));

        let body_h = h.saturating_sub(8).max(4);
        match self.step {
            0 | 1 => {
                let items = self.items_for_step(self.step);
                // Visual entries: headers, items, blanks.
                enum V {
                    Header(String),
                    Item(usize),
                    Blank,
                }
                let mut visual: Vec<V> = Vec::new();
                if self.step == 1 {
                    visual.push(V::Header("Opções de sistema (root/autostart)".into()));
                    for (idx, item) in items.iter().enumerate() {
                        if let Item::Sys(_) = item {
                            visual.push(V::Item(idx));
                        }
                    }
                    visual.push(V::Blank);
                }
                let groups: Vec<&catalog::GroupDef> = catalog::GROUPS
                    .iter()
                    .filter(|g| (self.step == 0) == g.select_default)
                    .collect();
                for g in groups {
                    let def = self
                        .sel
                        .defaults
                        .get(g.id)
                        .and_then(|id| catalog::app_by_id(id))
                        .map(|a| a.name)
                        .unwrap_or("—");
                    let header = if g.select_default {
                        format!(
                            "{}── {} — {} · padrão: {}{}{}",
                            ACCENT, g.title, g.desc, GREEN, def, RESET
                        )
                    } else {
                        format!("{}── {} — {}{}", ACCENT, g.title, g.desc, RESET)
                    };
                    visual.push(V::Header(header));
                    for (idx, item) in items.iter().enumerate() {
                        if let Item::App(a) = item {
                            if a.group == g.id {
                                visual.push(V::Item(idx));
                            }
                        }
                    }
                    visual.push(V::Blank);
                }
                // Ensure cursor visible.
                let cursor_visual = visual
                    .iter()
                    .position(|v| matches!(v, V::Item(i) if *i == self.cursor))
                    .unwrap_or(0);
                if cursor_visual < self.scroll {
                    self.scroll = cursor_visual;
                } else if cursor_visual >= self.scroll + body_h {
                    self.scroll = cursor_visual.saturating_sub(body_h - 1);
                }
                for v in visual.iter().skip(self.scroll).take(body_h) {
                    match v {
                        V::Header(t) => lines.push(fit_ansi(&format!(" {t}"), w)),
                        V::Blank => lines.push(String::new()),
                        V::Item(idx) => {
                            let item = &items[*idx];
                            let selected = *idx == self.cursor;
                            let row = self.render_item(item, w, selected);
                            lines.push(row);
                        }
                    }
                }
                while lines.len() < h.saturating_sub(2) {
                    lines.push(String::new());
                }
            }
            _ => {
                let plan = self.ensure_plan();
                let summary = plan.summary_lines();
                let max_scroll = summary.len().saturating_sub(body_h);
                if self.scroll > max_scroll {
                    self.scroll = max_scroll;
                }
                for l in summary.iter().skip(self.scroll).take(body_h) {
                    let styled = if l.starts_with("  +") || l.starts_with("  ✓") {
                        format!("{}{}{}", GREEN, l, RESET)
                    } else if l.starts_with("  !") {
                        format!("{}{}{}", YELLOW, l, RESET)
                    } else if l.starts_with("Sudo:") || l.starts_with("Executando como root") {
                        format!("{}{}{}", YELLOW, l, RESET)
                    } else if l.ends_with(':') && !l.starts_with(' ') {
                        format!("{}{}{}{}", BOLD, ACCENT, l, RESET)
                    } else {
                        l.clone()
                    };
                    lines.push(fit_ansi(&format!(" {styled}"), w));
                }
                while lines.len() < h.saturating_sub(2) {
                    lines.push(String::new());
                }
            }
        }
        // Footer.
        let needs_pw = self
            .plan
            .as_ref()
            .map(|p| p.needs_sudo)
            .unwrap_or(!self.env.is_root);
        let status = if self.status.is_empty() {
            if self.step == 2 {
                "Enter inicia a instalação · ↑↓ rola · Tab volta · q sai".to_string()
            } else if self.step == 0 {
                "↑↓ mover · Espaço marcar · d definir padrão · Tab próxima etapa · q sair".to_string()
            } else {
                "↑↓ mover · Espaço marcar · a tudo · n limpar apps · Tab próxima etapa".to_string()
            }
        } else {
            self.status.clone()
        };
        let pw_note = if needs_pw {
            format!("{DIM}sudo: senha pedida 1x{RESET}")
        } else {
            format!("{DIM}sem sudo{RESET}")
        };
        lines.push(format!("{}", "─".repeat(w)));
        lines.push(fit_ansi(&format!(" {ACCENT}{status}{RESET}   {pw_note}"), w));
        lines.truncate(h);
        lines
    }

    fn render_item(&self, item: &Item, w: usize, selected: bool) -> String {
        let bg = if selected { SELECT_BG } else { "" };
        let prefix = if selected { "›" } else { " " };
        match item {
            Item::Sys(opt) => {
                let (name, desc, on) = match opt {
                    SysOpt::Helper => (
                        "Helper privilegiado + sudoers",
                        "modos de energia/leve sem senha (helper em /usr/local/lib/infinite-shell)",
                        self.sel.sys_helper,
                    ),
                    SysOpt::Udev => (
                        "Regra udev de brilho + grupo video",
                        "brilho sem root e ajuste imediato dos dispositivos",
                        self.sel.sys_udev,
                    ),
                    SysOpt::Service => (
                        "Autostart e integração",
                        "Mango exec_once, autostart XDG e unidade systemd --user (se houver)",
                        self.sel.sys_service,
                    ),
                };
                let mark = if on {
                    format!("{GREEN}[x]{RESET}")
                } else {
                    format!("{MUTED}[ ]{RESET}")
                };
                let line = format!(
                    "{bg}{prefix} {mark} {BOLD}{:<34}{RESET}{bg} {DIM}{}{RESET}",
                    fit_plain(name, 34),
                    desc
                );
                fit_ansi(&format!(" {line}"), w)
            }
            Item::App(app) => {
                let on = self.sel.selected.contains(app.id);
                let mark = if on {
                    format!("{GREEN}[x]{RESET}")
                } else {
                    format!("{MUTED}[ ]{RESET}")
                };
                let installed = catalog::app_installed(&self.env, app);
                let inst = if installed {
                    format!("{GREEN}✓{RESET}")
                } else if on {
                    format!("{YELLOW}+{RESET}")
                } else {
                    " ".into()
                };
                let is_default = catalog::GROUPS
                    .iter()
                    .any(|g| g.select_default && self.sel.defaults.get(g.id).map(|d| d.as_str()) == Some(app.id));
                let star = if is_default {
                    format!("{YELLOW}★{RESET}")
                } else {
                    " ".into()
                };
                let pkg = catalog::package_spec(&self.env, app)
                    .map(|p| format!("{}: {}", self.env.pkg.id(), p))
                    .unwrap_or_else(|| "sem pacote".into());
                let name_w = 18usize;
                let pk_w = 22usize;
                let desc_w = 36usize;
                let line = format!(
                    "{bg}{prefix} {mark} {inst} {star} {WHITE}{:<name_w$}{RESET}{bg} {DIM}{:<pk_w$}{RESET}{bg} {}",
                    fit_plain(app.name, name_w),
                    fit_plain(&pkg, pk_w),
                    fit_plain(app.desc, desc_w),
                    name_w = name_w,
                    pk_w = pk_w,
                );
                let _ = desc_w;
                fit_ansi(&format!(" {line}"), w)
            }
        }
    }

    fn draw_password(&mut self, w: usize, h: usize, input: &str, error: &str) -> Vec<String> {
        let mut base = self.draw_select(w, h);
        // Dim background not necessary; overlay centered box.
        let bw = 64usize.min(w.saturating_sub(4)).max(40);
        let bh = 11usize.min(h.saturating_sub(2)).max(6);
        let x = (w.saturating_sub(bw)) / 2;
        let y = (h.saturating_sub(bh)) / 2;
        let inner = bw.saturating_sub(2);
        let mut box_lines: Vec<String> = Vec::new();
        box_lines.push(format!(" {BOLD}{ACCENT}Senha do administrador (sudo){RESET}"));
        box_lines.push(String::new());
        box_lines.push(format!(
            " {DIM}A senha será pedida uma única vez e reutilizada{RESET}"
        ));
        box_lines.push(format!(" {DIM}nas ações [root]. Ela não é armazenada em disco.{RESET}"));
        box_lines.push(String::new());
        let dots = "•".repeat(input.chars().count());
        let field = format!("{WHITE}{}{RESET}▌", fit_plain(&dots, inner.saturating_sub(2)));
        box_lines.push(format!(" {ACCENT}Usuário:{RESET} {}", self.env.user));
        box_lines.push(format!(" {ACCENT}Senha:{RESET}   {field}"));
        if !error.is_empty() {
            box_lines.push(format!(" {RED}{}{RESET}", fit_plain(error, inner)));
        } else {
            box_lines.push(String::new());
        }
        box_lines.push(format!(" {DIM}Enter confirmar · Esc cancelar{RESET}"));
        while box_lines.len() < bh {
            box_lines.push(String::new());
        }
        // Build border.
        let top = format!("╭{}╮", "─".repeat(bw.saturating_sub(2)));
        let bottom = format!("╰{}╯", "─".repeat(bw.saturating_sub(2)));
        let mut overlay: Vec<String> = Vec::new();
        overlay.push(format!("{ACCENT}{top}{RESET}"));
        for l in box_lines.into_iter().take(bh.saturating_sub(2)) {
            let pad = inner.saturating_sub(vis_width(&l));
            overlay.push(format!(
                "{ACCENT}│{RESET}{}{}{ACCENT}│{RESET}",
                fit_ansi(&l, inner),
                " ".repeat(pad)
            ));
        }
        overlay.push(format!("{ACCENT}{bottom}{RESET}"));
        // Overwrite base lines spanning box.
        for (i, ov) in overlay.iter().enumerate() {
            let row = y + i;
            if row < base.len() {
                let left = " ".repeat(x);
                let right = " ".repeat(w.saturating_sub(x + bw));
                let mut line = String::new();
                if x > 0 {
                    line.push_str(&left);
                }
                line.push_str(&fit_ansi(ov, bw));
                if !right.is_empty() {
                    line.push_str(&right);
                }
                base[row] = fit_ansi(&line, w);
            }
        }
        base
    }

    fn draw_running(
        &mut self,
        w: usize,
        h: usize,
        index: usize,
        total: usize,
        label: &str,
        logs: &VecDeque<String>,
        started: Instant,
    ) -> Vec<String> {
        let mut lines = self.draw_select(w, h);
        let bh = 16usize.min(h.saturating_sub(2));
        let bw = w.saturating_sub(4).min(100).max(40);
        let x = (w.saturating_sub(bw)) / 2;
        let y = (h.saturating_sub(bh)) / 2;
        let spinner = ['|', '/', '-', '\\'];
        let sp = spinner[((started.elapsed().as_millis() / 100) % 4) as usize];
        let frac = if total > 0 { index as f32 / total as f32 } else { 0.0 };
        let bar_w = bw.saturating_sub(18);
        let filled = ((bar_w as f32) * frac).round() as usize;
        let bar = format!(
            "{ACCENT}{}{MUTED}{}{RESET}",
            "█".repeat(filled.min(bar_w)),
            "░".repeat(bar_w.saturating_sub(filled))
        );
        let mut content: Vec<String> = Vec::new();
        content.push(format!(" {BOLD}{ACCENT}{sp} Instalando…{RESET}  {DIM}etapa {}/{} · {:.0}%{RESET}", index.max(1), total.max(1), frac * 100.0));
        content.push(format!(" {WHITE}{}{RESET}", fit_plain(label, bw.saturating_sub(4))));
        content.push(format!(" {bar}"));
        content.push(format!("{DIM}{}{RESET}", "─".repeat(bw.saturating_sub(2))));
        let log_rows = bh.saturating_sub(7);
        let start = logs.len().saturating_sub(log_rows);
        for l in logs.iter().skip(start).take(log_rows) {
            let color = if l.starts_with('✓') {
                GREEN
            } else if l.starts_with('✗') || l.starts_with('!') {
                RED
            } else {
                DIM
            };
            content.push(format!(" {color}{}{RESET}", fit_plain(l, bw.saturating_sub(4))));
        }
        while content.len() < bh.saturating_sub(2) {
            content.push(String::new());
        }
        content.push(format!(" {DIM}Aguarde… não feche o terminal.{RESET}"));
        let mut box_lines = Vec::new();
        box_lines.push(format!("{ACCENT}╭{}╮{RESET}", "─".repeat(bw.saturating_sub(2))));
        for l in content.into_iter().take(bh.saturating_sub(2)) {
            let inner = bw.saturating_sub(2);
            let pad = inner.saturating_sub(vis_width(&l));
            box_lines.push(format!(
                "{ACCENT}│{RESET}{}{}{ACCENT}│{RESET}",
                fit_ansi(&l, inner),
                " ".repeat(pad)
            ));
        }
        box_lines.push(format!("{ACCENT}╰{}╯{RESET}", "─".repeat(bw.saturating_sub(2))));
        for (i, ov) in box_lines.iter().enumerate() {
            let row = y + i;
            if row < lines.len() {
                let left = " ".repeat(x);
                let right = " ".repeat(w.saturating_sub(x + bw));
                let mut line = String::new();
                if x > 0 {
                    line.push_str(&left);
                }
                line.push_str(&fit_ansi(ov, bw));
                if !right.is_empty() {
                    line.push_str(&right);
                }
                lines[row] = fit_ansi(&line, w);
            }
        }
        lines
    }

    fn draw_done(&mut self, w: usize, h: usize, outcome: &ExecOutcome) -> Vec<String> {
        let mut lines = self.draw_select(w, h);
        let bw = w.saturating_sub(4).min(96).max(44);
        let bh = (outcome.failures.len() + outcome.notes.len() + 10).min(h.saturating_sub(2));
        let x = (w.saturating_sub(bw)) / 2;
        let y = (h.saturating_sub(bh)) / 2;
        let mut content: Vec<String> = Vec::new();
        if outcome.ok() {
            content.push(format!(" {BOLD}{GREEN}✓ Instalação concluída{RESET}"));
        } else {
            content.push(format!(" {BOLD}{RED}✗ Instalação concluída com falhas{RESET}"));
        }
        content.push(format!(
            " {DIM}Etapas concluídas: {}{RESET}",
            outcome.completed
        ));
        content.push(String::new());
        if !outcome.failures.is_empty() {
            content.push(format!(" {RED}Falhas:{RESET}"));
            for f in &outcome.failures {
                content.push(format!("  {RED}•{RESET} {}", fit_plain(f, bw.saturating_sub(8))));
            }
        }
        if !outcome.notes.is_empty() {
            content.push(format!(" {YELLOW}Avisos:{RESET}"));
            for n in &outcome.notes {
                content.push(format!("  {YELLOW}•{RESET} {}", fit_plain(n, bw.saturating_sub(8))));
            }
        }
        content.push(String::new());
        content.push(format!(
            " {ACCENT}Próximo passo:{RESET} {}",
            if self.env.wayland.is_empty() {
                "entre numa sessão Wayland e rode `infinite-shell daemon`"
            } else {
                "rode `infinite-shell daemon` (ou reinicie a sessão)"
            }
        ));
        content.push(format!(" {DIM}Enter/q para sair{RESET}"));
        let mut box_lines = Vec::new();
        box_lines.push(format!("{ACCENT}╭{}╮{RESET}", "─".repeat(bw.saturating_sub(2))));
        while content.len() < bh.saturating_sub(2) {
            content.push(String::new());
        }
        for l in content.into_iter().take(bh.saturating_sub(2)) {
            let inner = bw.saturating_sub(2);
            let pad = inner.saturating_sub(vis_width(&l));
            box_lines.push(format!(
                "{ACCENT}│{RESET}{}{}{ACCENT}│{RESET}",
                fit_ansi(&l, inner),
                " ".repeat(pad)
            ));
        }
        box_lines.push(format!("{ACCENT}╰{}╯{RESET}", "─".repeat(bw.saturating_sub(2))));
        for (i, ov) in box_lines.iter().enumerate() {
            let row = y + i;
            if row < lines.len() {
                let left = " ".repeat(x);
                let right = " ".repeat(w.saturating_sub(x + bw));
                let mut line = String::new();
                if x > 0 {
                    line.push_str(&left);
                }
                line.push_str(&fit_ansi(ov, bw));
                if !right.is_empty() {
                    line.push_str(&right);
                }
                lines[row] = fit_ansi(&line, w);
            }
        }
        lines
    }

    fn render(&mut self, w: usize, h: usize) -> Vec<String> {
        enum Snap {
            Select,
            Password(String, String),
            Running(usize, usize, String, VecDeque<String>, Instant),
            Done(ExecOutcome),
        }
        let snap = match &self.mode {
            Mode::Select => Snap::Select,
            Mode::Password { input, error } => Snap::Password(input.clone(), error.clone()),
            Mode::Running { index, total, label, logs, started, .. } => {
                Snap::Running(*index, *total, label.clone(), logs.clone(), *started)
            }
            Mode::Done(o) => Snap::Done(ExecOutcome {
                failures: o.failures.clone(),
                notes: o.notes.clone(),
                completed: o.completed,
            }),
        };
        match snap {
            Snap::Select => self.draw_select(w, h),
            Snap::Password(i, e) => self.draw_password(w, h, &i, &e),
            Snap::Running(idx, tot, lab, lgs, st) => {
                self.draw_running(w, h, idx, tot, &lab, &lgs, st)
            }
            Snap::Done(o) => self.draw_done(w, h, &o),
        }
    }
}

fn key_is_ctrlc(k: &Key) -> bool {
    matches!(k, Key::CtrlC)
}

fn flush_frame(lines: &[String], w: usize, h: usize) {
    let mut out = String::new();
    out.push_str("\x1b[H");
    for i in 0..h {
        out.push_str("\x1b[2K");
        if let Some(l) = lines.get(i) {
            out.push_str(&pad_ansi(l, w));
        }
        if i + 1 < h {
            out.push_str("\r\n");
        }
    }
    let mut stdout = std::io::stdout();
    let _ = stdout.write_all(out.as_bytes());
    let _ = stdout.flush();
}

pub fn run(env: EnvInfo, bin_dir: Option<PathBuf>) -> Result<ExecOutcome, String> {
    let term = RawTerm::enable()
        .ok_or_else(|| "terminal interativo indisponível (use --dry-run ou --yes)".to_string())?;
    let mut tui = Tui::new(env, bin_dir);
    let mut dirty = true;
    let mut last_tick = Instant::now();
    let mut last_size = (0usize, 0usize);
    loop {
        let (w, h) = term_size();
        if last_size != (w, h) {
            last_size = (w, h);
            dirty = true;
        }
        if matches!(tui.mode, Mode::Running { .. }) {
            if tui.handle_running_progress() {
                dirty = true;
            }
            if last_tick.elapsed() >= Duration::from_millis(90) {
                last_tick = Instant::now();
                dirty = true;
            }
        }
        if dirty {
            let lines = tui.render(w, h);
            flush_frame(&lines, w, h);
            dirty = false;
        }
        if matches!(tui.mode, Mode::Running { .. }) {
            let keys = read_keys(40);
            for k in keys {
                let _ = tui.handle_key(k);
            }
            continue;
        }
        let keys = read_keys(150);
        for k in keys {
            if let Some(exit) = tui.handle_key(k) {
                if exit {
                    drop(term);
                    return Ok(tui.exit_outcome.unwrap_or_default());
                }
                dirty = true;
                break;
            }
            dirty = true;
        }
    }
}
