//! Very small MPRIS client built directly on top of libdbus loaded at runtime.
//!
//! Loading libdbus with `dlopen` keeps the binary buildable on systems without
//! D-Bus development headers (and on musl), while still giving fast, in-process
//! MPRIS polling instead of spawning `playerctl` every second.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

const DBUS_BUS_SESSION: c_int = 0;
const DBUS_TYPE_INVALID: c_int = 0;
const DBUS_TYPE_STRING: c_int = b's' as c_int;
const DBUS_TYPE_OBJECT_PATH: c_int = b'o' as c_int;
const DBUS_TYPE_INT64: c_int = b'x' as c_int;
const DBUS_TYPE_UINT64: c_int = b't' as c_int;
const DBUS_TYPE_INT32: c_int = b'i' as c_int;
const DBUS_TYPE_UINT32: c_int = b'u' as c_int;
const DBUS_TYPE_BOOLEAN: c_int = b'b' as c_int;
const DBUS_TYPE_DOUBLE: c_int = b'd' as c_int;
const DBUS_TYPE_BYTE: c_int = b'y' as c_int;
const DBUS_TYPE_ARRAY: c_int = b'a' as c_int;
const DBUS_TYPE_DICT_ENTRY: c_int = b'e' as c_int;
const DBUS_TYPE_VARIANT: c_int = b'v' as c_int;
const DBUS_TYPE_STRUCT: c_int = b'r' as c_int;

#[repr(C)]
struct DbError {
    name: *const c_char,
    message: *const c_char,
    dummy: [u64; 6],
}

#[repr(C)]
struct DbMessageIter {
    // Opaque scratch buffer, larger than libdbus' struct DBusMessageIter.
    _buf: [u64; 16],
}

impl Default for DbMessageIter {
    fn default() -> Self {
        Self { _buf: [0; 16] }
    }
}

enum DbConnection {}
enum DbMessage {}

type FnBusGetPrivate = unsafe extern "C" fn(c_int, *mut DbError) -> *mut DbConnection;
type FnConnUnref = unsafe extern "C" fn(*mut DbConnection);
type FnConnClose = unsafe extern "C" fn(*mut DbConnection);
type FnSetExit = unsafe extern "C" fn(*mut DbConnection, c_int);
type FnNewMethodCall =
    unsafe extern "C" fn(*const c_char, *const c_char, *const c_char, *const c_char) -> *mut DbMessage;
type FnMsgUnref = unsafe extern "C" fn(*mut DbMessage);
type FnSendWithReply = unsafe extern "C" fn(
    *mut DbConnection,
    *mut DbMessage,
    c_int,
    *mut DbError,
) -> *mut DbMessage;
type FnErrorInit = unsafe extern "C" fn(*mut DbError);
type FnErrorFree = unsafe extern "C" fn(*mut DbError);
type FnIterInit = unsafe extern "C" fn(*mut DbMessage, *mut DbMessageIter) -> c_int;
type FnIterInitAppend = unsafe extern "C" fn(*mut DbMessage, *mut DbMessageIter);
type FnIterAppendBasic = unsafe extern "C" fn(*mut DbMessageIter, c_int, *const c_void) -> c_int;
type FnIterGetArgType = unsafe extern "C" fn(*mut DbMessageIter) -> c_int;
type FnIterGetBasic = unsafe extern "C" fn(*mut DbMessageIter, *mut c_void);
type FnIterRecurse = unsafe extern "C" fn(*mut DbMessageIter, *mut DbMessageIter);
type FnIterNext = unsafe extern "C" fn(*mut DbMessageIter) -> c_int;
type FnIterOpen = unsafe extern "C" fn(
    *mut DbMessageIter,
    c_int,
    *const c_char,
    *mut DbMessageIter,
) -> c_int;
type FnIterClose = unsafe extern "C" fn(*mut DbMessageIter, *mut DbMessageIter) -> c_int;

struct Lib {
    _handle: *mut c_void,
    bus_get_private: FnBusGetPrivate,
    conn_unref: FnConnUnref,
    conn_close: FnConnClose,
    set_exit: FnSetExit,
    new_method_call: FnNewMethodCall,
    msg_unref: FnMsgUnref,
    send_with_reply: FnSendWithReply,
    error_init: FnErrorInit,
    error_free: FnErrorFree,
    iter_init: FnIterInit,
    iter_init_append: FnIterInitAppend,
    iter_append_basic: FnIterAppendBasic,
    iter_get_arg_type: FnIterGetArgType,
    iter_get_basic: FnIterGetBasic,
    iter_recurse: FnIterRecurse,
    iter_next: FnIterNext,
    iter_open: FnIterOpen,
    iter_close: FnIterClose,
}

unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

fn load_lib() -> Option<&'static Lib> {
    static LIB: OnceLock<Option<Lib>> = OnceLock::new();
    LIB.get_or_init(|| unsafe {
        let mut handle = std::ptr::null_mut();
        for name in ["libdbus-1.so.3", "libdbus-1.so"] {
            if let Ok(c) = CString::new(name) {
                handle = libc::dlopen(c.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
                if !handle.is_null() {
                    break;
                }
            }
        }
        if handle.is_null() {
            return None;
        }
        macro_rules! sym {
            ($name:literal, $ty:ty) => {{
                let c = CString::new($name).ok()?;
                let p = libc::dlsym(handle, c.as_ptr());
                if p.is_null() {
                    return None;
                }
                std::mem::transmute::<*mut c_void, $ty>(p)
            }};
        }
        Some(Lib {
            _handle: handle,
            bus_get_private: sym!("dbus_bus_get_private", FnBusGetPrivate),
            conn_unref: sym!("dbus_connection_unref", FnConnUnref),
            conn_close: sym!("dbus_connection_close", FnConnClose),
            set_exit: sym!("dbus_connection_set_exit_on_disconnect", FnSetExit),
            new_method_call: sym!("dbus_message_new_method_call", FnNewMethodCall),
            msg_unref: sym!("dbus_message_unref", FnMsgUnref),
            send_with_reply: sym!("dbus_connection_send_with_reply_and_block", FnSendWithReply),
            error_init: sym!("dbus_error_init", FnErrorInit),
            error_free: sym!("dbus_error_free", FnErrorFree),
            iter_init: sym!("dbus_message_iter_init", FnIterInit),
            iter_init_append: sym!("dbus_message_iter_init_append", FnIterInitAppend),
            iter_append_basic: sym!("dbus_message_iter_append_basic", FnIterAppendBasic),
            iter_get_arg_type: sym!("dbus_message_iter_get_arg_type", FnIterGetArgType),
            iter_get_basic: sym!("dbus_message_iter_get_basic", FnIterGetBasic),
            iter_recurse: sym!("dbus_message_iter_recurse", FnIterRecurse),
            iter_next: sym!("dbus_message_iter_next", FnIterNext),
            iter_open: sym!("dbus_message_iter_open_container", FnIterOpen),
            iter_close: sym!("dbus_message_iter_close_container", FnIterClose),
        })
    })
    .as_ref()
}

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Str(String),
    Obj(String),
    I64(i64),
    U64(u64),
    I32(i32),
    U32(u32),
    Bool(bool),
    Byte(u8),
    Double(f64),
    Array(Vec<Val>),
    Dict(Vec<(String, Val)>),
    Variant(Box<Val>),
    Struct(Vec<Val>),
    Other,
}

impl Val {
    fn unwrap_variant(self) -> Val {
        match self {
            Val::Variant(v) => v.unwrap_variant(),
            other => other,
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            Val::Str(s) | Val::Obj(s) => Some(s),
            Val::Variant(v) => v.as_str(),
            _ => None,
        }
    }
    fn as_i64(&self) -> Option<i64> {
        match self {
            Val::I64(v) => Some(*v),
            Val::U64(v) => Some(*v as i64),
            Val::I32(v) => Some(*v as i64),
            Val::U32(v) => Some(*v as i64),
            Val::Byte(v) => Some(*v as i64),
            Val::Variant(v) => v.as_i64(),
            _ => None,
        }
    }
    fn as_f64(&self) -> Option<f64> {
        match self {
            Val::Double(v) => Some(*v),
            Val::I64(v) => Some(*v as f64),
            Val::Variant(v) => v.as_f64(),
            _ => None,
        }
    }
    fn as_bool(&self) -> Option<bool> {
        match self {
            Val::Bool(v) => Some(*v),
            Val::Variant(v) => v.as_bool(),
            _ => None,
        }
    }
    fn as_array(&self) -> Option<&[Val]> {
        match self {
            Val::Array(v) => Some(v),
            Val::Variant(v) => v.as_array(),
            _ => None,
        }
    }
    fn as_dict(&self) -> Option<&[(String, Val)]> {
        match self {
            Val::Dict(v) => Some(v),
            Val::Variant(v) => v.as_dict(),
            _ => None,
        }
    }
}

fn dict_get<'a>(dict: &'a [(String, Val)], key: &str) -> Option<&'a Val> {
    dict.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

struct RawConn {
    lib: &'static Lib,
    conn: *mut DbConnection,
}

unsafe impl Send for RawConn {}

impl Drop for RawConn {
    fn drop(&mut self) {
        unsafe {
            (self.lib.conn_close)(self.conn);
            (self.lib.conn_unref)(self.conn);
        }
    }
}

unsafe fn parse_iter(it: *mut DbMessageIter) -> Val {
    let lib = match load_lib() {
        Some(l) => l,
        None => return Val::Other,
    };
    let t = unsafe { (lib.iter_get_arg_type)(it) };
    match t {
        DBUS_TYPE_STRING | DBUS_TYPE_OBJECT_PATH => {
            let mut p: *const c_char = std::ptr::null();
            unsafe { (lib.iter_get_basic)(it, &mut p as *mut _ as *mut c_void) };
            if p.is_null() {
                Val::Str(String::new())
            } else {
                let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
                if t == DBUS_TYPE_OBJECT_PATH { Val::Obj(s) } else { Val::Str(s) }
            }
        }
        DBUS_TYPE_INT64 => {
            let mut v: i64 = 0;
            unsafe { (lib.iter_get_basic)(it, &mut v as *mut _ as *mut c_void) };
            Val::I64(v)
        }
        DBUS_TYPE_UINT64 => {
            let mut v: u64 = 0;
            unsafe { (lib.iter_get_basic)(it, &mut v as *mut _ as *mut c_void) };
            Val::U64(v)
        }
        DBUS_TYPE_INT32 => {
            let mut v: i32 = 0;
            unsafe { (lib.iter_get_basic)(it, &mut v as *mut _ as *mut c_void) };
            Val::I32(v)
        }
        DBUS_TYPE_UINT32 => {
            let mut v: u32 = 0;
            unsafe { (lib.iter_get_basic)(it, &mut v as *mut _ as *mut c_void) };
            Val::U32(v)
        }
        DBUS_TYPE_BYTE => {
            let mut v: u8 = 0;
            unsafe { (lib.iter_get_basic)(it, &mut v as *mut _ as *mut c_void) };
            Val::Byte(v)
        }
        DBUS_TYPE_DOUBLE => {
            let mut v: f64 = 0.0;
            unsafe { (lib.iter_get_basic)(it, &mut v as *mut _ as *mut c_void) };
            Val::Double(v)
        }
        DBUS_TYPE_BOOLEAN => {
            let mut v: c_int = 0;
            unsafe { (lib.iter_get_basic)(it, &mut v as *mut _ as *mut c_void) };
            Val::Bool(v != 0)
        }
        DBUS_TYPE_ARRAY => {
            let mut sub = DbMessageIter::default();
            unsafe { (lib.iter_recurse)(it, &mut sub) };
            let elem = unsafe { (lib.iter_get_arg_type)(&mut sub) };
            if elem == DBUS_TYPE_DICT_ENTRY {
                let mut entries = Vec::new();
                while unsafe { (lib.iter_get_arg_type)(&mut sub) } != DBUS_TYPE_INVALID {
                    let mut entry = DbMessageIter::default();
                    unsafe { (lib.iter_recurse)(&mut sub, &mut entry) };
                    let key = unsafe { parse_iter(&mut entry) };
                    let val = if unsafe { (lib.iter_next)(&mut entry) } != 0 {
                        unsafe { parse_iter(&mut entry) }
                    } else {
                        Val::Other
                    };
                    if let Some(k) = key.as_str() {
                        entries.push((k.to_string(), val));
                    }
                    if unsafe { (lib.iter_next)(&mut sub) } == 0 {
                        break;
                    }
                }
                Val::Dict(entries)
            } else {
                let mut vals = Vec::new();
                while unsafe { (lib.iter_get_arg_type)(&mut sub) } != DBUS_TYPE_INVALID {
                    vals.push(unsafe { parse_iter(&mut sub) });
                    if unsafe { (lib.iter_next)(&mut sub) } == 0 {
                        break;
                    }
                }
                Val::Array(vals)
            }
        }
        DBUS_TYPE_VARIANT => {
            let mut sub = DbMessageIter::default();
            unsafe { (lib.iter_recurse)(it, &mut sub) };
            Val::Variant(Box::new(unsafe { parse_iter(&mut sub) }))
        }
        DBUS_TYPE_STRUCT => {
            let mut sub = DbMessageIter::default();
            unsafe { (lib.iter_recurse)(it, &mut sub) };
            let mut vals = Vec::new();
            while unsafe { (lib.iter_get_arg_type)(&mut sub) } != DBUS_TYPE_INVALID {
                vals.push(unsafe { parse_iter(&mut sub) });
                if unsafe { (lib.iter_next)(&mut sub) } == 0 {
                    break;
                }
            }
            Val::Struct(vals)
        }
        _ => Val::Other,
    }
}

enum Arg<'a> {
    Str(&'a str),
    Obj(&'a str),
    I64(i64),
    VariantF64(f64),
}

impl Arg<'_> {
    fn append(&self, lib: &'static Lib, iter: &mut DbMessageIter) -> bool {
        unsafe {
            match self {
                Arg::Str(s) => {
                    let c = CString::new(*s).unwrap_or_default();
                    let p = c.as_ptr();
                    (lib.iter_append_basic)(iter, DBUS_TYPE_STRING, &p as *const _ as *const c_void) != 0
                }
                Arg::Obj(s) => {
                    let c = CString::new(*s).unwrap_or_default();
                    let p = c.as_ptr();
                    (lib.iter_append_basic)(iter, DBUS_TYPE_OBJECT_PATH, &p as *const _ as *const c_void) != 0
                }
                Arg::I64(v) => {
                    let p = *v;
                    (lib.iter_append_basic)(iter, DBUS_TYPE_INT64, &p as *const _ as *const c_void) != 0
                }
                Arg::VariantF64(v) => {
                    let mut sub = DbMessageIter::default();
                    let sig = CString::new("d").unwrap();
                    if (lib.iter_open)(iter, DBUS_TYPE_VARIANT, sig.as_ptr(), &mut sub) == 0 {
                        return false;
                    }
                    let p = *v;
                    (lib.iter_append_basic)(&mut sub, DBUS_TYPE_DOUBLE, &p as *const _ as *const c_void) != 0
                        && (lib.iter_close)(iter, &mut sub) != 0
                }
            }
        }
    }
}

fn take_error(lib: &'static Lib, err: &mut DbError) -> Option<String> {
    unsafe {
        if err.name.is_null() {
            return None;
        }
        let name = CStr::from_ptr(err.name).to_string_lossy().into_owned();
        let msg = if err.message.is_null() {
            String::new()
        } else {
            CStr::from_ptr(err.message).to_string_lossy().into_owned()
        };
        (lib.error_free)(err);
        (lib.error_init)(err);
        Some(if msg.is_empty() { name } else { format!("{name}: {msg}") })
    }
}

struct Conn {
    lib: &'static Lib,
    raw: RawConn,
}

impl Conn {
    fn connect() -> Result<Self, String> {
        let lib = load_lib().ok_or_else(|| "libdbus-1 não encontrada".to_string())?;
        unsafe {
            let mut err: DbError = std::mem::zeroed();
            (lib.error_init)(&mut err);
            let conn = (lib.bus_get_private)(DBUS_BUS_SESSION, &mut err);
            if conn.is_null() {
                let e = take_error(lib, &mut err).unwrap_or_else(|| "sem barramento de sessão".into());
                return Err(e);
            }
            (lib.set_exit)(conn, 0);
            Ok(Self { lib, raw: RawConn { lib, conn } })
        }
    }

    fn call(&self, dest: &str, path: &str, iface: &str, method: &str, args: &[Arg]) -> Result<Val, String> {
        let lib = self.lib;
        let cd = CString::new(dest).unwrap();
        let cp = CString::new(path).unwrap();
        let ci = CString::new(iface).unwrap();
        let cm = CString::new(method).unwrap();
        unsafe {
            let msg = (lib.new_method_call)(cd.as_ptr(), cp.as_ptr(), ci.as_ptr(), cm.as_ptr());
            if msg.is_null() {
                return Err("falha ao criar mensagem D-Bus".into());
            }
            let mut iter = DbMessageIter::default();
            (lib.iter_init_append)(msg, &mut iter);
            let mut ok = true;
            for a in args {
                if !a.append(lib, &mut iter) {
                    ok = false;
                    break;
                }
            }
            if !ok {
                (lib.msg_unref)(msg);
                return Err("falha ao montar argumentos D-Bus".into());
            }
            let mut err: DbError = std::mem::zeroed();
            (lib.error_init)(&mut err);
            let reply = (lib.send_with_reply)(self.raw.conn, msg, 900, &mut err);
            (lib.msg_unref)(msg);
            if reply.is_null() {
                return Err(take_error(lib, &mut err).unwrap_or_else(|| "sem resposta D-Bus".into()));
            }
            let mut rit = DbMessageIter::default();
            let val = if (lib.iter_init)(reply, &mut rit) != 0 {
                parse_iter(&mut rit)
            } else {
                Val::Other
            };
            (lib.msg_unref)(reply);
            Ok(val)
        }
    }

    fn properties_get(&self, dest: &str, path: &str, iface: &str, prop: &str) -> Result<Val, String> {
        let v = self.call(
            dest,
            path,
            "org.freedesktop.DBus.Properties",
            "Get",
            &[Arg::Str(iface), Arg::Str(prop)],
        )?;
        Ok(v.unwrap_variant())
    }

    fn properties_get_all(&self, dest: &str, path: &str, iface: &str) -> Result<Vec<(String, Val)>, String> {
        let v = self.call(
            dest,
            path,
            "org.freedesktop.DBus.Properties",
            "GetAll",
            &[Arg::Str(iface)],
        )?;
        match v.unwrap_variant() {
            Val::Dict(d) => Ok(d),
            _ => Err("GetAll: resposta inesperada".into()),
        }
    }

    fn list_players(&self) -> Result<Vec<String>, String> {
        let v = self.call(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "ListNames",
            &[],
        )?;
        let mut names = Vec::new();
        if let Some(arr) = v.as_array() {
            for n in arr {
                if let Some(s) = n.as_str() {
                    if s.starts_with("org.mpris.MediaPlayer2.") {
                        names.push(s.to_string());
                    }
                }
            }
        }
        Ok(names)
    }
}

#[derive(Clone, Debug)]
pub struct MprisState {
    pub available: bool,
    pub player: String,
    pub player_bus: String,
    pub identity: String,
    pub status: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub art_url: String,
    pub trackid: String,
    pub length_us: i64,
    pub position_us: i64,
    pub sampled_at: Instant,
    pub can_next: bool,
    pub can_prev: bool,
    pub can_play: bool,
    pub can_pause: bool,
    pub volume: f32,
    pub error: Option<String>,
}

impl Default for MprisState {
    fn default() -> Self {
        Self {
            available: false,
            player: String::new(),
            player_bus: String::new(),
            identity: String::new(),
            status: "Stopped".into(),
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            art_url: String::new(),
            trackid: String::new(),
            length_us: 0,
            position_us: 0,
            sampled_at: Instant::now(),
            can_next: false,
            can_prev: false,
            can_play: true,
            can_pause: true,
            volume: 1.0,
            error: None,
        }
    }
}

impl MprisState {
    pub fn is_playing(&self) -> bool {
        self.available && self.status == "Playing"
    }
    pub fn position_now_us(&self) -> i64 {
        let extra = if self.is_playing() {
            (self.sampled_at.elapsed().as_micros() as i64).max(0)
        } else {
            0
        };
        let pos = self.position_us + extra;
        if self.length_us > 0 { pos.min(self.length_us) } else { pos }
    }
    pub fn progress(&self) -> f32 {
        if self.length_us <= 0 {
            0.0
        } else {
            (self.position_now_us() as f32 / self.length_us as f32).clamp(0.0, 1.0)
        }
    }
    pub fn has_track(&self) -> bool {
        self.available && (!self.title.is_empty() || !self.artist.is_empty())
    }
    pub fn player_name(&self) -> String {
        if !self.identity.is_empty() {
            self.identity.clone()
        } else if !self.player.is_empty() {
            self.player.clone()
        } else {
            "Player".into()
        }
    }
}

#[derive(Clone, Debug)]
pub enum MprisCmd {
    PlayPause,
    Next,
    Previous,
    Play,
    Pause,
    Seek(i64),
    SetProgress(f32),
    SetVolume(f32),
    Refresh,
}

pub type SharedMpris = Arc<Mutex<MprisState>>;

pub fn spawn_mpris(preferred: String) -> (SharedMpris, Sender<MprisCmd>) {
    let state = Arc::new(Mutex::new(MprisState::default()));
    let (tx, rx) = mpsc::channel::<MprisCmd>();
    let shared = state.clone();
    thread::Builder::new()
        .name("mpris".into())
        .spawn(move || media_loop(shared, rx, preferred))
        .ok();
    (state, tx)
}

fn media_loop(
    shared: SharedMpris,
    rx: mpsc::Receiver<MprisCmd>,
    preferred: String,
) {
    let mut conn: Option<Conn> = None;
    let mut current_bus = String::new();
    let mut last_connect_attempt: Option<Instant> = None;
    let mut wait = Duration::from_millis(800);
    loop {
        // Commands first (non-blocking drain).
        let mut got_cmd = false;
        while let Ok(cmd) = rx.try_recv() {
            got_cmd = true;
            if let Some(c) = conn.as_ref() {
                if let Err(e) = handle_cmd(c, &shared, &mut current_bus, &cmd) {
                    if let Ok(mut s) = shared.lock() {
                        s.error = Some(e);
                    }
                }
            }
            wait = Duration::from_millis(80);
        }
        let now = Instant::now();
        let should_poll = got_cmd || last_connect_attempt.map(|t| t.elapsed() >= wait).unwrap_or(true);
        if should_poll {
            if conn.is_none() && last_connect_attempt.map(|t| t.elapsed() >= Duration::from_millis(2500)).unwrap_or(true) {
                last_connect_attempt = Some(now);
                match Conn::connect() {
                    Ok(c) => conn = Some(c),
                    Err(e) => {
                        if let Ok(mut s) = shared.lock() {
                            s.available = false;
                            s.error = Some(e);
                        }
                    }
                }
            }
            if let Some(c) = conn.as_ref() {
                match refresh(c, &shared, &preferred, &mut current_bus) {
                    Ok(playing) => {
                        wait = if playing { Duration::from_millis(450) } else { Duration::from_millis(1200) };
                        if let Ok(mut s) = shared.lock() {
                            s.error = None;
                        }
                    }
                    Err(e) => {
                        if let Ok(mut s) = shared.lock() {
                            s.available = false;
                            s.error = Some(e);
                        }
                        // Connection may have died — reconnect on next rounds.
                        conn = None;
                        last_connect_attempt = Some(Instant::now());
                        wait = Duration::from_millis(2500);
                    }
                }
            }
        }
        match rx.recv_timeout(wait.min(Duration::from_millis(800))) {
            Ok(cmd) => {
                // Put it back by handling inline; simplest is to process here
                // and loop with a short wait.
                if let Some(c) = conn.as_ref() {
                    let _ = handle_cmd(c, &shared, &mut current_bus, &cmd);
                }
                wait = Duration::from_millis(80);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn refresh(
    conn: &Conn,
    shared: &SharedMpris,
    preferred: &str,
    current_bus: &mut String,
) -> Result<bool, String> {
    let players = conn.list_players()?;
    if players.is_empty() {
        let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
        *s = MprisState::default();
        *current_bus = String::new();
        return Ok(false);
    }
    // Rank candidates: preferred player > currently playing > current bus.
    let mut chosen: Option<(String, Vec<(String, Val)>)> = None;
    let mut best_score = -1;
    for bus in &players {
        let props = match conn.properties_get_all(bus, "/org/mpris/MediaPlayer2", "org.mpris.MediaPlayer2.Player") {
            Ok(p) => p,
            Err(_) => continue,
        };
        let status = dict_get(&props, "PlaybackStatus")
            .and_then(|v| v.as_str())
            .unwrap_or("Stopped")
            .to_string();
        let mut score = 0;
        if !preferred.is_empty() && bus.ends_with(preferred) {
            score += 100;
        }
        if bus == current_bus {
            score += 20;
        }
        if status == "Playing" {
            score += 50;
        }
        if score > best_score {
            best_score = score;
            chosen = Some((bus.clone(), props));
        }
    }
    let Some((bus, props)) = chosen else {
        let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
        s.available = false;
        return Ok(false);
    };
    *current_bus = bus.clone();
    let identity = conn
        .properties_get_all(&bus, "/org/mpris/MediaPlayer2", "org.mpris.MediaPlayer2")
        .ok()
        .and_then(|p| dict_get(&p, "Identity").and_then(|v| v.as_str()).map(String::from))
        .unwrap_or_default();
    let status = dict_get(&props, "PlaybackStatus")
        .and_then(|v| v.as_str())
        .unwrap_or("Stopped")
        .to_string();
    let mut title = String::new();
    let mut artist = String::new();
    let mut album = String::new();
    let mut art_url = String::new();
    let mut trackid = String::new();
    let mut length_us = 0i64;
    if let Some(meta) = dict_get(&props, "Metadata").and_then(|v| v.as_dict()) {
        title = dict_get(meta, "xesam:title").and_then(|v| v.as_str()).unwrap_or("").to_string();
        album = dict_get(meta, "xesam:album").and_then(|v| v.as_str()).unwrap_or("").to_string();
        art_url = dict_get(meta, "mpris:artUrl").and_then(|v| v.as_str()).unwrap_or("").to_string();
        trackid = dict_get(meta, "mpris:trackid").and_then(|v| v.as_str()).unwrap_or("").to_string();
        length_us = dict_get(meta, "mpris:length").and_then(|v| v.as_i64()).unwrap_or(0);
        if let Some(arr) = dict_get(meta, "xesam:artist").and_then(|v| v.as_array()) {
            artist = arr.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", ");
        }
        if artist.is_empty() {
            artist = dict_get(meta, "xesam:albumArtist")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", "))
                .unwrap_or_default();
        }
    }
    let position_us = if let Some(v) = dict_get(&props, "Position") {
        v.as_i64().unwrap_or(0)
    } else {
        conn.properties_get(&bus, "/org/mpris/MediaPlayer2", "org.mpris.MediaPlayer2.Player", "Position")
            .ok()
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
    };
    let can_next = dict_get(&props, "CanGoNext").and_then(|v| v.as_bool()).unwrap_or(false);
    let can_prev = dict_get(&props, "CanGoPrevious").and_then(|v| v.as_bool()).unwrap_or(false);
    let can_play = dict_get(&props, "CanPlay").and_then(|v| v.as_bool()).unwrap_or(true);
    let can_pause = dict_get(&props, "CanPause").and_then(|v| v.as_bool()).unwrap_or(true);
    let volume = dict_get(&props, "Volume").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
    let short = bus.trim_start_matches("org.mpris.MediaPlayer2.").to_string();
    let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
    let same_track = s.trackid == trackid && s.title == title && s.player_bus == bus;
    let prev_status = s.status.clone();
    let prev_title = s.title.clone();
    let prev_artist = s.artist.clone();
    let prev_len = s.length_us;
    s.available = true;
    s.player = short;
    s.player_bus = bus;
    s.identity = identity;
    s.status = status.clone();
    s.title = if title.is_empty() { prev_title } else { title };
    s.artist = artist;
    s.album = album;
    s.art_url = art_url;
    s.trackid = trackid;
    s.length_us = length_us;
    s.can_next = can_next;
    s.can_prev = can_prev;
    s.can_play = can_play;
    s.can_pause = can_pause;
    s.volume = volume;
    // Keep running position while playing if the player does not report
    // Position (some do); otherwise sync to the reported value.
    if same_track && position_us == 0 && prev_status == "Playing" && status == "Playing" {
        s.position_us = s.position_now_us();
    } else {
        s.position_us = position_us;
    }
    s.sampled_at = Instant::now();
    let playing = status == "Playing";
    let _ = prev_artist;
    let _ = prev_len;
    Ok(playing)
}

fn handle_cmd(
    conn: &Conn,
    shared: &SharedMpris,
    current_bus: &mut String,
    cmd: &MprisCmd,
) -> Result<(), String> {
    let (bus, player_iface) = {
        let s = shared.lock().unwrap_or_else(|e| e.into_inner());
        if !s.available {
            return Ok(());
        }
        (s.player_bus.clone(), "org.mpris.MediaPlayer2.Player")
    };
    if bus.is_empty() {
        return Ok(());
    }
    let path = "/org/mpris/MediaPlayer2";
    match cmd {
        MprisCmd::PlayPause => {
            let _ = conn.call(&bus, path, player_iface, "PlayPause", &[])?;
        }
        MprisCmd::Play => {
            let _ = conn.call(&bus, path, player_iface, "Play", &[])?;
        }
        MprisCmd::Pause => {
            let _ = conn.call(&bus, path, player_iface, "Pause", &[])?;
        }
        MprisCmd::Next => {
            let _ = conn.call(&bus, path, player_iface, "Next", &[])?;
        }
        MprisCmd::Previous => {
            let _ = conn.call(&bus, path, player_iface, "Previous", &[])?;
        }
        MprisCmd::Seek(delta) => {
            let _ = conn.call(&bus, path, player_iface, "Seek", &[Arg::I64(*delta)])?;
            let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
            s.position_us = (s.position_now_us() + *delta).max(0);
            s.sampled_at = Instant::now();
        }
        MprisCmd::SetProgress(frac) => {
            let (tid, len) = {
                let s = shared.lock().unwrap_or_else(|e| e.into_inner());
                (s.trackid.clone(), s.length_us)
            };
            if len <= 0 {
                return Ok(());
            }
            let pos = ((*frac).clamp(0.0, 1.0) * len as f32) as i64;
            let track = if tid.is_empty() { "/org/mpris/MediaPlayer2/Track/1".to_string() } else { tid };
            let _ = conn.call(&bus, path, player_iface, "SetPosition", &[Arg::Obj(&track), Arg::I64(pos)])?;
            let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
            s.position_us = pos;
            s.sampled_at = Instant::now();
        }
        MprisCmd::SetVolume(v) => {
            let v = (*v).clamp(0.0, 1.5);
            let _ = conn.call(
                &bus,
                path,
                "org.freedesktop.DBus.Properties",
                "Set",
                &[
                    Arg::Str(player_iface),
                    Arg::Str("Volume"),
                    Arg::VariantF64(v as f64),
                ],
            )?;
        }
        MprisCmd::Refresh => {}
    }
    let _ = current_bus;
    Ok(())
}

/// Helper used by tests and fallbacks: parse MPRIS metadata from a raw
/// key/value list.
pub fn format_time(us: i64) -> String {
    let secs = (us.max(0) / 1_000_000) as u64;
    format!("{}:{:02}", secs / 60, secs % 60)
}

pub fn parse_lrc_time(tag: &str) -> Option<i64> {
    // mm:ss.xx
    let (m, rest) = tag.split_once(':')?;
    let (s, frac) = match rest.split_once('.') {
        Some((s, f)) => (s, f),
        None => (rest, ""),
    };
    let m: i64 = m.trim().parse().ok()?;
    let s: i64 = s.trim().parse().ok()?;
    let ms: i64 = if frac.is_empty() {
        0
    } else {
        let mut f = frac.trim().to_string();
        while f.len() < 3 {
            f.push('0');
        }
        f[..3].parse().ok()?
    };
    Some((m * 60 + s) * 1_000_000 + ms * 1000)
}

#[allow(dead_code)]
fn _unused(_: HashMap<String, String>) {}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lrc_time() {
        assert_eq!(parse_lrc_time("01:02.50"), Some(62_500_000));
        assert_eq!(parse_lrc_time("0:03"), Some(3_000_000));
    }
    #[test]
    fn time_format() {
        assert_eq!(format_time(125_000_000), "2:05");
    }
}
