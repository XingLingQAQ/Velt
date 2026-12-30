//! Full-path ownership checks for the Task Manager debugger registration.

use std::borrow::Cow;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;

use windows::Win32::Foundation::{ERROR_INVALID_NAME, HANDLE};
use windows::Win32::Security::{TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Registry::{
    HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_SET_VALUE, KEY_WOW64_64KEY, REG_EXPAND_SZ,
    REG_SAM_FLAGS, REG_SZ, RegDeleteValueW,
};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::core::{PCWSTR, w};

use crate::CoreError;
use crate::process::{open_process_token, query_token_buffer};
use crate::registry::{self, RegistryKey, decode_string, io_error};

const TASKMGR_IFEO: PCWSTR = w!(
    "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Image File Execution Options\\taskmgr.exe"
);
const IFEO_TASKMGR_ARG: &str = "--ifeo-taskmgr";
const IFEO_LEGACY_ARGS: &[&str] = &[IFEO_TASKMGR_ARG, "--from-taskmgr"];
const IFEO_READ_ACCESS: REG_SAM_FLAGS = REG_SAM_FLAGS(KEY_QUERY_VALUE.0 | KEY_WOW64_64KEY.0);
const IFEO_WRITE_ACCESS: REG_SAM_FLAGS =
    REG_SAM_FLAGS(KEY_QUERY_VALUE.0 | KEY_SET_VALUE.0 | KEY_WOW64_64KEY.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IfeoRemoveOutcome {
    Removed,
    Missing,
    Foreign,
}

/// What a successful read of the 64-bit Task Manager registration found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IfeoRegistration {
    Missing,
    CurrentVelt,
    Other,
}

/// Registry changes distinguish a failed write from a failed read-back.
#[derive(Debug)]
pub enum IfeoChangeError {
    Write(CoreError),
    Verify(Option<CoreError>),
}

impl From<CoreError> for IfeoChangeError {
    fn from(error: CoreError) -> Self {
        Self::Write(error)
    }
}

impl std::fmt::Display for IfeoChangeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Write(error) => write!(f, "IFEO write: {error}"),
            Self::Verify(Some(error)) => write!(f, "IFEO read-back: {error}"),
            Self::Verify(None) => f.write_str("IFEO read-back did not match the requested value"),
        }
    }
}

impl std::error::Error for IfeoChangeError {}

pub fn is_elevated() -> bool {
    query_elevation().unwrap_or(false)
}

/// Returns no status if the current process token cannot be inspected.
pub fn query_elevation() -> Option<bool> {
    // SAFETY: the current-process pseudo-handle is always valid.
    let token = open_process_token(unsafe { GetCurrentProcess() }, TOKEN_QUERY).ok()?;
    let data = query_token_buffer(HANDLE(token.as_raw_handle()), TokenElevation).ok()?;
    if std::mem::size_of_val(data.as_slice()) < size_of::<TOKEN_ELEVATION>() {
        return None;
    }
    // SAFETY: query_token_buffer returned an aligned buffer at least TOKEN_ELEVATION in size.
    let elevation = unsafe { &*data.as_ptr().cast::<TOKEN_ELEVATION>() };
    Some(elevation.TokenIsElevated != 0)
}

fn query_ifeo_debugger() -> Result<Option<(u32, String)>, CoreError> {
    let Some(key) = RegistryKey::open(HKEY_LOCAL_MACHINE, TASKMGR_IFEO, IFEO_READ_ACCESS)? else {
        return Ok(None);
    };
    Ok(key
        .value("Debugger")?
        .map(|(kind, data)| (kind.0, decode_string(&data))))
}

/// Distinguishes an unreadable registry from a confirmed missing or foreign registration.
pub fn query_taskmgr_replacement() -> Result<IfeoRegistration, CoreError> {
    let Some((kind, debugger)) = query_ifeo_debugger()? else {
        return Ok(IfeoRegistration::Missing);
    };
    let exe = std::env::current_exe().map_err(io_error)?;
    Ok(classify_registration(
        kind,
        &debugger,
        &exe.to_string_lossy(),
    ))
}

fn classify_registration(kind: u32, debugger: &str, exe: &str) -> IfeoRegistration {
    if is_debugger_string(kind) && debugger_matches(debugger, exe) {
        IfeoRegistration::CurrentVelt
    } else {
        IfeoRegistration::Other
    }
}

fn is_debugger_string(kind: u32) -> bool {
    kind == REG_SZ.0 || kind == REG_EXPAND_SZ.0
}

pub fn is_taskmgr_replaced() -> bool {
    matches!(
        query_taskmgr_replacement(),
        Ok(IfeoRegistration::CurrentVelt)
    )
}

fn can_safely_strip_verbatim(stripped: &str) -> bool {
    if stripped.len() >= 260 {
        return false;
    }
    let rest = if let Some(unc) = stripped.strip_prefix(r"\\") {
        unc
    } else {
        let bytes = stripped.as_bytes();
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/')
        {
            &stripped[3..]
        } else {
            return false;
        }
    };
    !rest.split(['\\', '/']).any(|seg| {
        seg.is_empty() || seg == "." || seg == ".." || seg.ends_with('.') || seg.ends_with(' ')
    })
}

fn normalize_ifeo_path(path: &str) -> Cow<'_, str> {
    let stripped = path
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| path.strip_prefix(r"\\?\unc\"))
        .map(|rest| format!(r"\\{rest}"))
        .filter(|candidate| can_safely_strip_verbatim(candidate))
        .or_else(|| {
            path.strip_prefix(r"\\?\")
                .filter(|rest| can_safely_strip_verbatim(rest))
                .map(str::to_owned)
        });
    match stripped {
        Some(s) if s.contains('/') => Cow::Owned(s.replace('/', "\\")),
        Some(s) => Cow::Owned(s),
        None if !path.starts_with(r"\\?\") && path.contains('/') => {
            Cow::Owned(path.replace('/', "\\"))
        }
        None => Cow::Borrowed(path),
    }
}

fn parse_ifeo_debugger_exe(debugger: &str) -> Option<&str> {
    let mut rest = debugger.trim();
    for arg in IFEO_LEGACY_ARGS {
        if rest.len() > arg.len() {
            let split = rest.len() - arg.len();
            if rest.is_char_boundary(split)
                && rest[split..].eq_ignore_ascii_case(arg)
                && rest[..split].ends_with(char::is_whitespace)
            {
                rest = rest[..split].trim_end();
                break;
            }
        }
    }
    let path = rest
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(rest)
        .trim();
    if path.is_empty() || path.contains(['"', '\0', '\r', '\n']) {
        return None;
    }
    let normalized = normalize_ifeo_path(path);
    if !std::path::Path::new(normalized.as_ref()).is_absolute() {
        return None;
    }
    Some(path)
}

fn is_velt_portable_filename(name: &str) -> bool {
    name.eq_ignore_ascii_case("velt.exe")
        || (name.len() > 10
            && name
                .get(..6)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("velt-v"))
            && name
                .get(name.len() - 4..)
                .is_some_and(|suffix| suffix.eq_ignore_ascii_case(".exe")))
}

fn same_dir_portable_sibling(debugger_exe: &str, current_exe: &str) -> bool {
    let dbg_norm = normalize_ifeo_path(debugger_exe);
    let cur_norm = normalize_ifeo_path(current_exe);
    let dbg_path = std::path::Path::new(dbg_norm.as_ref());
    let cur_path = std::path::Path::new(cur_norm.as_ref());
    let (Some(dbg_dir), Some(cur_dir)) = (dbg_path.parent(), cur_path.parent()) else {
        return false;
    };
    let (Some(dbg_name), Some(cur_name)) = (
        dbg_path.file_name().and_then(|n| n.to_str()),
        cur_path.file_name().and_then(|n| n.to_str()),
    ) else {
        return false;
    };
    dbg_dir
        .to_string_lossy()
        .eq_ignore_ascii_case(&cur_dir.to_string_lossy())
        && is_velt_portable_filename(dbg_name)
        && is_velt_portable_filename(cur_name)
}

fn debugger_matches(debugger: &str, exe: &str) -> bool {
    let norm_exe = normalize_ifeo_path(exe);
    std::path::Path::new(norm_exe.as_ref()).is_absolute()
        && parse_ifeo_debugger_exe(debugger)
            .is_some_and(|path| normalize_ifeo_path(path).eq_ignore_ascii_case(norm_exe.as_ref()))
}

fn debugger_owned_or_portable_sibling(debugger: &str, current_exe: &str) -> bool {
    let norm_cur = normalize_ifeo_path(current_exe);
    std::path::Path::new(norm_cur.as_ref()).is_absolute()
        && parse_ifeo_debugger_exe(debugger).is_some_and(|path| {
            normalize_ifeo_path(path).eq_ignore_ascii_case(norm_cur.as_ref())
                || same_dir_portable_sibling(path, current_exe)
        })
}

fn format_ifeo_debugger(exe: &str) -> String {
    let clean = normalize_ifeo_path(exe);
    format!("\"{clean}\" {IFEO_TASKMGR_ARG}")
}

pub fn needs_ifeo_sync(debugger: &str, current_exe: &str) -> bool {
    if !debugger_owned_or_portable_sibling(debugger, current_exe) {
        return false;
    }
    debugger.trim() != format_ifeo_debugger(current_exe)
}

pub fn sync_taskmgr_replacement_if_needed() {
    if !is_elevated() {
        return;
    }
    let Ok(Some((kind, debugger))) = query_ifeo_debugger() else {
        return;
    };
    if !is_debugger_string(kind) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if needs_ifeo_sync(&debugger, &exe.to_string_lossy()) {
        let _ = set_taskmgr_replacement(true);
    }
}

fn classify_remove_existing(existing: Option<(u32, &str)>, current_exe: &str) -> IfeoRemoveOutcome {
    let Some((kind, value)) = existing else {
        return IfeoRemoveOutcome::Missing;
    };
    if !is_debugger_string(kind) || !debugger_owned_or_portable_sibling(value, current_exe) {
        IfeoRemoveOutcome::Foreign
    } else {
        IfeoRemoveOutcome::Removed
    }
}

pub fn remove_taskmgr_replacement() -> Result<IfeoRemoveOutcome, IfeoChangeError> {
    let exe = std::env::current_exe().map_err(io_error)?;
    let exe_str = exe.to_string_lossy();
    let Some(key) = RegistryKey::open(HKEY_LOCAL_MACHINE, TASKMGR_IFEO, IFEO_WRITE_ACCESS)? else {
        return Ok(IfeoRemoveOutcome::Missing);
    };
    let Some((kind, data)) = key.value("Debugger")? else {
        return Ok(IfeoRemoveOutcome::Missing);
    };
    let decoded = decode_string(&data);
    if classify_remove_existing(Some((kind.0, &decoded)), &exe_str) != IfeoRemoveOutcome::Removed {
        return Ok(IfeoRemoveOutcome::Foreign);
    }
    // SAFETY: key has set-value access and the value name is static NUL-terminated UTF-16.
    let status = unsafe { RegDeleteValueW(key.0, w!("Debugger")) };
    if registry::is_missing(status) {
        return Ok(IfeoRemoveOutcome::Missing);
    }
    status.ok().map_err(|_| registry::error(status))?;
    drop(key);
    if query_ifeo_debugger()
        .map_err(|e| IfeoChangeError::Verify(Some(e)))?
        .is_some_and(|(kind, remaining)| {
            is_debugger_string(kind) && debugger_owned_or_portable_sibling(&remaining, &exe_str)
        })
    {
        return Err(IfeoChangeError::Verify(None));
    }
    Ok(IfeoRemoveOutcome::Removed)
}

pub fn set_taskmgr_replacement(enable: bool) -> Result<(), IfeoChangeError> {
    if !enable {
        let _ = remove_taskmgr_replacement()?;
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(io_error)?;
    let exe_str = exe.to_string_lossy();
    if exe_str.is_empty() || exe_str.contains(['"', '\0', '\r', '\n']) {
        return Err(CoreError::Win32(ERROR_INVALID_NAME.0).into());
    }
    let clean_exe = normalize_ifeo_path(&exe_str);
    // IFEO's Debugger is a command line; quote paths containing spaces and pass --ifeo-taskmgr.
    let formatted = format_ifeo_debugger(&clean_exe);
    let data: Vec<_> = std::ffi::OsStr::new(&formatted)
        .encode_wide()
        .chain(Some(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    let key = RegistryKey::create_with_access(HKEY_LOCAL_MACHINE, TASKMGR_IFEO, IFEO_WRITE_ACCESS)?;
    if let Some((kind, existing_data)) = key.value("Debugger")?
        && (kind != REG_SZ && kind != REG_EXPAND_SZ
            || !debugger_owned_or_portable_sibling(&decode_string(&existing_data), &exe_str))
    {
        return Err(CoreError::Win32(windows::Win32::Foundation::ERROR_ALREADY_EXISTS.0).into());
    }
    key.set_value("Debugger", REG_SZ, &data)?;
    drop(key);
    if !query_ifeo_debugger()
        .map_err(|e| IfeoChangeError::Verify(Some(e)))?
        .is_some_and(|(kind, readback)| {
            classify_registration(kind, &readback, &exe_str) == IfeoRegistration::CurrentVelt
        })
    {
        return Err(IfeoChangeError::Verify(None));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
