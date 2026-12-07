//! Administrator elevation. R6Fixer changes network, power and registry settings, so it must
//! run elevated; if it was started normally it relaunches itself through the UAC prompt.

#[cfg(windows)]
mod imp {
    use std::os::windows::ffi::OsStrExt;

    use windows_sys::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW, SW_SHOWNORMAL};

    fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
        s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn is_admin() -> bool {
        // SAFETY: no arguments, returns a BOOL.
        unsafe { IsUserAnAdmin() != 0 }
    }

    /// Start a new elevated copy of this executable. True if Windows accepted the request.
    pub fn relaunch_as_admin() -> bool {
        let Ok(exe) = std::env::current_exe() else { return false };
        let args: Vec<String> = std::env::args().skip(1).collect();
        let params = args.iter().map(|a| format!("\"{}\"", a.replace('"', "\\\""))).collect::<Vec<_>>().join(" ");
        let (verb, file, params) = (wide("runas"), wide(exe), wide(params));
        // SAFETY: all pointers are NUL-terminated UTF-16 buffers that outlive the call.
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                params.as_ptr(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        result as usize > 32
    }

    pub fn show_error(message: &str) {
        let (text, title) = (wide(message), wide(crate::APP_TITLE));
        // SAFETY: NUL-terminated UTF-16 buffers, no owner window.
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR) };
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn is_admin() -> bool {
        false
    }
    pub fn relaunch_as_admin() -> bool {
        false
    }
    pub fn show_error(message: &str) {
        eprintln!("{message}");
    }
}

pub use imp::{is_admin, relaunch_as_admin, show_error};

/// Whether this process may continue as the app: it is elevated already. Otherwise this
/// requests elevation (the elevated copy takes over, so we return `false` to exit) or, if the
/// user declined, explains why the app cannot run.
pub fn ensure_admin_or_relaunch() -> bool {
    if is_admin() {
        return true;
    }
    if !relaunch_as_admin() {
        show_error("R6Fixer requires Administrator privileges. Please relaunch as Administrator.");
    }
    false
}
