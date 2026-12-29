//! Minimal PAM bindings loaded through `dlopen`.
//!
//! This avoids a link-time dependency on libpam (which is not present on all
//! distros/musl systems) and still uses the system's real authentication stack
//! (`/etc/pam.d/*`) for the lock screen, greeter and password change form.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::OnceLock;

const PAM_SUCCESS: c_int = 0;
const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;
const PAM_ERROR_MSG: c_int = 3;
const PAM_TEXT_INFO: c_int = 4;
const PAM_CONV_ERR: c_int = 19;
const PAM_AUTHTOK: c_int = 6;

#[repr(C)]
struct PamMessage {
    msg_style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct PamResponse {
    resp: *mut c_char,
    resp_retcode: c_int,
}

#[repr(C)]
struct PamConv {
    conv: Option<
        unsafe extern "C" fn(
            c_int,
            *mut *const PamMessage,
            *mut *mut PamResponse,
            *mut c_void,
        ) -> c_int,
    >,
    appdata_ptr: *mut c_void,
}

type FnStart = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    *const PamConv,
    *mut *mut c_void,
) -> c_int;
type FnEnd = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type FnOne = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type FnSetItem = unsafe extern "C" fn(*mut c_void, c_int, *const c_void) -> c_int;
type FnStrError = unsafe extern "C" fn(*mut c_void, c_int) -> *const c_char;

struct Lib {
    _handle: *mut c_void,
    start: FnStart,
    end: FnEnd,
    authenticate: FnOne,
    acct_mgmt: FnOne,
    chauthtok: FnOne,
    open_session: FnOne,
    close_session: FnOne,
    set_item: FnSetItem,
    strerror: FnStrError,
}

unsafe impl Send for Lib {}
unsafe impl Sync for Lib {}

fn load_lib() -> Option<&'static Lib> {
    static LIB: OnceLock<Option<Lib>> = OnceLock::new();
    LIB.get_or_init(|| unsafe {
        let mut handle = std::ptr::null_mut();
        for name in ["libpam.so.0", "libpam.so", "libpam.so.1"] {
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
            start: sym!("pam_start", FnStart),
            end: sym!("pam_end", FnEnd),
            authenticate: sym!("pam_authenticate", FnOne),
            acct_mgmt: sym!("pam_acct_mgmt", FnOne),
            chauthtok: sym!("pam_chauthtok", FnOne),
            open_session: sym!("pam_open_session", FnOne),
            close_session: sym!("pam_close_session", FnOne),
            set_item: sym!("pam_set_item", FnSetItem),
            strerror: sym!("pam_strerror", FnStrError),
        })
    })
    .as_ref()
}

pub fn available() -> bool {
    load_lib().is_some()
}

struct ConvCtx {
    username: CString,
    password: CString,
    new_password: Option<CString>,
}

unsafe extern "C" fn conversation(
    num_msg: c_int,
    msg: *mut *const PamMessage,
    resp: *mut *mut PamResponse,
    appdata_ptr: *mut c_void,
) -> c_int {
    if num_msg <= 0 || msg.is_null() || resp.is_null() || appdata_ptr.is_null() {
        return PAM_CONV_ERR;
    }
    let ctx = unsafe { &mut *(appdata_ptr as *mut ConvCtx) };
    let count = num_msg as usize;
    let arr = unsafe { libc::calloc(count, std::mem::size_of::<PamResponse>()) as *mut PamResponse };
    if arr.is_null() {
        return PAM_CONV_ERR;
    }
    for i in 0..count {
        let mp = unsafe { *msg.add(i) };
        if mp.is_null() {
            continue;
        }
        let (style, text) = unsafe {
            let m = &*mp;
            let t = if m.msg.is_null() {
                String::new()
            } else {
                CStr::from_ptr(m.msg).to_string_lossy().to_lowercase()
            };
            (m.msg_style, t)
        };
        let answer: *const c_char = match style {
            PAM_PROMPT_ECHO_OFF => {
                if let Some(newp) = ctx.new_password.as_ref() {
                    let asks_old = text.contains("current")
                        || text.contains("atual")
                        || text.contains("old")
                        || text.contains("(current");
                    if asks_old {
                        ctx.password.as_ptr()
                    } else {
                        newp.as_ptr()
                    }
                } else {
                    ctx.password.as_ptr()
                }
            }
            PAM_PROMPT_ECHO_ON => ctx.username.as_ptr(),
            PAM_ERROR_MSG | PAM_TEXT_INFO => std::ptr::null(),
            _ => ctx.password.as_ptr(),
        };
        let resp_ptr = if answer.is_null() {
            unsafe { libc::calloc(1, 1) as *mut c_char }
        } else {
            let len = unsafe { CStr::from_ptr(answer).to_bytes().len() };
            let p = unsafe { libc::malloc(len + 1) as *mut c_char };
            if p.is_null() {
                return PAM_CONV_ERR;
            }
            unsafe {
                std::ptr::copy_nonoverlapping(answer as *const u8, p as *mut u8, len);
                *p.add(len) = 0;
            }
            p
        };
        unsafe {
            (*arr.add(i)).resp = resp_ptr;
            (*arr.add(i)).resp_retcode = 0;
        }
    }
    unsafe {
        *resp = arr;
    }
    PAM_SUCCESS
}

fn friendly_error(lib: Option<&Lib>, pamh: *mut c_void, rc: c_int) -> String {
    match rc {
        7 => "Senha incorreta".into(),
        10 => "Usuário não encontrado".into(),
        11 => "Muitas tentativas; tente novamente mais tarde".into(),
        12 => "Senha expirada; altere sua senha".into(),
        9 => "Serviço de autenticação indisponível".into(),
        6 => "Permissão negada".into(),
        20 | 21 | 22 | 23 | 24 | 25 | 26 => "Nova senha rejeitada (muito curta ou insegura)".into(),
        _ => {
            if let Some(lib) = lib {
                unsafe {
                    let p = (lib.strerror)(pamh, rc);
                    if !p.is_null() {
                        let s = CStr::from_ptr(p).to_string_lossy().into_owned();
                        if !s.is_empty() {
                            return format!("Falha PAM ({rc}): {s}");
                        }
                    }
                }
            }
            format!("Falha de autenticação (código {rc})")
        }
    }
}

fn blocked_username(user: &str) -> bool {
    user.is_empty() || user.contains('\n') || user.contains('\0')
}

/// Authenticates `user` through PAM using the system `login` stack.
pub fn authenticate(user: &str, password: &str) -> Result<(), String> {
    if blocked_username(user) {
        return Err("Usuário inválido".into());
    }
    let lib = load_lib().ok_or_else(|| "libpam não encontrada neste sistema".to_string())?;
    let service = CString::new("login").unwrap();
    let cuser = CString::new(user).unwrap_or_default();
    let cpass = CString::new(password).unwrap_or_default();
    let mut ctx = Box::new(ConvCtx {
        username: cuser.clone(),
        password: cpass,
        new_password: None,
    });
    let conv = PamConv {
        conv: Some(conversation),
        appdata_ptr: &mut *ctx as *mut ConvCtx as *mut c_void,
    };
    unsafe {
        let mut pamh: *mut c_void = std::ptr::null_mut();
        let rc = (lib.start)(service.as_ptr(), cuser.as_ptr(), &conv, &mut pamh);
        if rc != PAM_SUCCESS || pamh.is_null() {
            return Err(format!("PAM start falhou ({rc})"));
        }
        let auth_rc = (lib.authenticate)(pamh, 0);
        let acct_rc = if auth_rc == PAM_SUCCESS {
            (lib.acct_mgmt)(pamh, 0)
        } else {
            auth_rc
        };
        let status = if acct_rc == 0 { auth_rc } else { acct_rc };
        let result = if auth_rc == PAM_SUCCESS
            && (acct_rc == PAM_SUCCESS || acct_rc == 12)
        {
            Ok(())
        } else {
            Err(friendly_error(Some(lib), pamh, if auth_rc != PAM_SUCCESS { auth_rc } else { acct_rc }))
        };
        (lib.end)(pamh, status);
        drop(ctx);
        result
    }
}

/// Opens a PAM session (used by the greeter after successful auth).
pub fn open_session(user: &str, password: &str) -> Result<(), String> {
    let lib = load_lib().ok_or_else(|| "libpam não encontrada".to_string())?;
    let service = CString::new("login").unwrap();
    let cuser = CString::new(user).map_err(|_| "usuário inválido")?;
    let cpass = CString::new(password).unwrap_or_default();
    let mut ctx = Box::new(ConvCtx {
        username: cuser.clone(),
        password: cpass,
        new_password: None,
    });
    let conv = PamConv { conv: Some(conversation), appdata_ptr: &mut *ctx as *mut ConvCtx as *mut c_void };
    unsafe {
        let mut pamh: *mut c_void = std::ptr::null_mut();
        let rc = (lib.start)(service.as_ptr(), cuser.as_ptr(), &conv, &mut pamh);
        if rc != PAM_SUCCESS || pamh.is_null() {
            return Err(format!("PAM start falhou ({rc})"));
        }
        let rc = (lib.open_session)(pamh, 0);
        (lib.end)(pamh, rc);
        drop(ctx);
        if rc == PAM_SUCCESS { Ok(()) } else { Err(format!("pam_open_session falhou ({rc})")) }
    }
}


/// Closes a PAM session opened with `open_session` (best effort).
pub fn close_session(user: &str) {
    let Some(lib) = load_lib() else { return };
    let Ok(service) = CString::new("login") else { return };
    let Ok(cuser) = CString::new(user) else { return };
    let ctx = Box::new(ConvCtx {
        username: cuser.clone(),
        password: CString::default(),
        new_password: None,
    });
    let conv = PamConv { conv: Some(conversation), appdata_ptr: &*ctx as *const ConvCtx as *mut c_void };
    unsafe {
        let mut pamh: *mut c_void = std::ptr::null_mut();
        let rc = (lib.start)(service.as_ptr(), cuser.as_ptr(), &conv, &mut pamh);
        if rc == PAM_SUCCESS && !pamh.is_null() {
            let rc = (lib.close_session)(pamh, 0);
            (lib.end)(pamh, rc);
        }
    }
}

/// Verifies the current password and changes it through PAM.
pub fn change_password(user: &str, old_password: &str, new_password: &str) -> Result<(), String> {
    if blocked_username(user) {
        return Err("Usuário inválido".into());
    }
    if new_password.is_empty() {
        return Err("A nova senha não pode ser vazia".into());
    }
    if new_password.len() < 4 {
        return Err("A nova senha é muito curta".into());
    }
    authenticate(user, old_password).map_err(|e| {
        if e.contains("incorreta") { "Senha atual incorreta".to_string() } else { e }
    })?;
    let lib = load_lib().ok_or_else(|| "libpam não encontrada neste sistema".to_string())?;
    let cuser = CString::new(user).map_err(|_| "usuário inválido")?;
    let cold = CString::new(old_password).unwrap_or_default();
    let cnew = CString::new(new_password).unwrap_or_default();

    let mut last_err = String::new();
    for service_name in ["passwd", "chpasswd", "login"] {
        let service = CString::new(service_name).unwrap();
        let mut ctx = Box::new(ConvCtx {
            username: cuser.clone(),
            password: cold.clone(),
            new_password: Some(cnew.clone()),
            });
        let conv = PamConv {
            conv: Some(conversation),
            appdata_ptr: &mut *ctx as *mut ConvCtx as *mut c_void,
        };
        unsafe {
            let mut pamh: *mut c_void = std::ptr::null_mut();
            let rc = (lib.start)(service.as_ptr(), cuser.as_ptr(), &conv, &mut pamh);
            if rc != PAM_SUCCESS || pamh.is_null() {
                last_err = format!("PAM start ({service_name}) falhou ({rc})");
                continue;
            }
            // Pre-seed the current token so most stacks only prompt for the
            // new password (and its confirmation).
            let _ = (lib.set_item)(pamh, PAM_AUTHTOK, cold.as_ptr() as *const c_void);
            let rc = (lib.chauthtok)(pamh, 0);
            let msg = if rc == PAM_SUCCESS { String::new() } else { friendly_error(Some(lib), pamh, rc) };
            (lib.end)(pamh, rc);
            drop(ctx);
            if rc == PAM_SUCCESS {
                return Ok(());
            }
            last_err = msg;
        }
    }
    Err(if last_err.is_empty() { "Não foi possível alterar a senha".into() } else { last_err })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_loads_or_gracefully_skips() {
        // Most Linux systems have libpam; if not present we simply ensure the
        // graceful error path works.
        if available() {
            let r = authenticate("infinite-shell-user-that-does-not-exist", "x");
            assert!(r.is_err());
        } else {
            assert!(authenticate("root", "x").is_err());
        }
    }
}
