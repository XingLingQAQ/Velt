//! Privileged process inspection and control: PPL protection queries, system-wide
//! handle enumeration & forced remote closing, token privilege editing, and
//! `SYSTEM` / `TrustedInstaller` process launching (pure user-mode Win32/NT APIs).

use std::ffi::c_void;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    DUPLICATE_CLOSE_SOURCE, DuplicateHandle, ERROR_ACCESS_DENIED, ERROR_INSUFFICIENT_BUFFER,
    ERROR_INVALID_DATA, ERROR_INVALID_PARAMETER, ERROR_NO_TOKEN, ERROR_NOT_ALL_ASSIGNED,
    ERROR_NOT_ENOUGH_MEMORY, ERROR_PRIVILEGE_NOT_HELD, FILETIME, GetLastError, HANDLE, LUID,
};
use windows::Win32::Security::{
    AdjustTokenPrivileges, DuplicateTokenEx, GetTokenInformation, ImpersonateSelf, IsWellKnownSid,
    LUID_AND_ATTRIBUTES, LookupPrivilegeNameW, LookupPrivilegeValueW, RevertToSelf,
    SE_ASSIGNPRIMARYTOKEN_NAME, SE_DEBUG_NAME, SE_IMPERSONATE_NAME, SE_INCREASE_QUOTA_NAME,
    SE_PRIVILEGE_ENABLED, SE_PRIVILEGE_ENABLED_BY_DEFAULT, SE_TCB_NAME, SecurityImpersonation,
    SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_PRIVILEGES, TOKEN_ADJUST_SESSIONID,
    TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_PRIVILEGES, TOKEN_QUERY, TOKEN_USER, TokenPrimary,
    TokenPrivileges, TokenSessionId, TokenUser, WinLocalSystemSid,
};
use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId;
use windows::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx, SC_HANDLE,
    SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO, SERVICE_QUERY_STATUS, SERVICE_RUNNING,
    SERVICE_START, SERVICE_STATUS_PROCESS, StartServiceW,
};
use windows::Win32::System::Threading::{
    CREATE_NEW_CONSOLE, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, CreateProcessWithTokenW,
    GetCurrentProcess, GetCurrentThread, GetProcessTimes, LOGON_WITH_PROFILE, OpenProcess,
    OpenThreadToken, PROCESS_DUP_HANDLE, PROCESS_INFORMATION, PROCESS_QUERY_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SUSPEND_RESUME, STARTUPINFOW,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use crate::CoreError;

const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xc000_0004_u32 as i32;
const STATUS_ACCESS_DENIED: i32 = 0xc000_0022_u32 as i32;
const PROCESS_PROTECTION_INFORMATION: u32 = 61;
const SYSTEM_EXTENDED_HANDLE_INFORMATION: u32 = 64;
const MAX_HANDLE_QUERY_BUFFER: usize = 256 * 1024 * 1024;

/// RAII thread-local privilege guard.
///
/// Enables a privilege on the calling thread's impersonation token (creating a
/// thread-local self-impersonation token if none is active) and restores the
/// previous state on `Drop`, leaving the process token untouched and avoiding
/// cross-thread races in `VeltService`.
pub(crate) struct ScopedPrivilege {
    token: Option<OwnedHandle>,
    prev_state: TOKEN_PRIVILEGES,
    restore_prev: bool,
    revert_self: bool,
}

impl Drop for ScopedPrivilege {
    fn drop(&mut self) {
        if self.restore_prev
            && let Some(ref token) = self.token
        {
            // SAFETY: Restoring the previously saved single-privilege TOKEN_PRIVILEGES.
            let _ = unsafe {
                AdjustTokenPrivileges(
                    HANDLE(token.as_raw_handle()),
                    false,
                    Some(&self.prev_state),
                    0,
                    None,
                    None,
                )
            };
        }
        // Drop the thread token handle before reverting impersonation.
        self.token = None;
        if self.revert_self {
            // SAFETY: Reverting the self-impersonation started by `acquire_privilege`.
            let _ = unsafe { RevertToSelf() };
        }
    }
}

pub(crate) fn acquire_privilege(name: PCWSTR) -> Option<ScopedPrivilege> {
    let mut luid = LUID::default();
    // SAFETY: `name` is a static NUL-terminated privilege name string.
    if unsafe { LookupPrivilegeValueW(None, name, &mut luid) }.is_err() {
        return None;
    }

    let mut revert_self = false;
    let mut raw_token = HANDLE::default();
    // SAFETY: Checking if the calling thread already has an impersonation token.
    let open_res = unsafe {
        OpenThreadToken(
            GetCurrentThread(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            true,
            &mut raw_token,
        )
    };
    if let Err(err) = open_res {
        if (err.code().0 as u32 & 0xffff) == ERROR_NO_TOKEN.0 {
            // SAFETY: Creating a thread-local copy of the process token so privilege
            // adjustments stay strictly scoped to this thread.
            if unsafe { ImpersonateSelf(SecurityImpersonation) }.is_err() {
                return None;
            }
            revert_self = true;
            // SAFETY: Opening the newly created thread impersonation token.
            if unsafe {
                OpenThreadToken(
                    GetCurrentThread(),
                    TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
                    true,
                    &mut raw_token,
                )
            }
            .is_err()
            {
                // SAFETY: ImpersonateSelf succeeded above, so revert before returning.
                let _ = unsafe { RevertToSelf() };
                return None;
            }
        } else {
            return None;
        }
    }

    // SAFETY: raw_token is a newly opened owned thread token handle.
    let token = unsafe { OwnedHandle::from_raw_handle(raw_token.0) };
    let tp = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: luid,
            Attributes: SE_PRIVILEGE_ENABLED,
        }],
    };
    let mut prev_state = TOKEN_PRIVILEGES::default();
    let mut prev_len = 0u32;
    // SAFETY: Enabling one privilege on the thread token while capturing previous state.
    let ok = unsafe {
        AdjustTokenPrivileges(
            HANDLE(token.as_raw_handle()),
            false,
            Some(&tp),
            size_of::<TOKEN_PRIVILEGES>() as u32,
            Some(&mut prev_state),
            Some(&mut prev_len),
        )
    }
    .is_ok();
    // SAFETY: Reading thread-local Win32 error immediately after AdjustTokenPrivileges;
    // Windows returns Ok with ERROR_NOT_ALL_ASSIGNED when the token lacks the privilege.
    let assigned = ok && unsafe { GetLastError() } != ERROR_NOT_ALL_ASSIGNED;

    if !assigned {
        drop(token);
        if revert_self {
            // SAFETY: Reverting self-impersonation on failure.
            let _ = unsafe { RevertToSelf() };
        }
        return None;
    }

    Some(ScopedPrivilege {
        token: Some(token),
        prev_state,
        restore_prev: !revert_self && prev_state.PrivilegeCount > 0,
        revert_self,
    })
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationProcess(
        process: HANDLE,
        information_class: u32,
        information: *mut c_void,
        information_length: u32,
        return_length: *mut u32,
    ) -> i32;

    fn NtQuerySystemInformation(
        information_class: u32,
        information: *mut c_void,
        information_length: u32,
        return_length: *mut u32,
    ) -> i32;
}

/// Windows `SYSTEM_HANDLE_TABLE_ENTRY_INFO_EX` (40 bytes on x64).
#[repr(C)]
#[derive(Clone, Copy)]
struct SystemHandleTableEntryInfoExRaw {
    object: usize,
    unique_process_id: usize,
    handle_value: usize,
    granted_access: u32,
    creator_back_trace_index: u16,
    object_type_index: u16,
    handle_attributes: u32,
    reserved: u32,
}

/// Decoded `PS_PROTECTED_TYPE` (low 3 bits of `PS_PROTECTION`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtectionType {
    None,
    ProtectedLight,
    Protected,
    Unknown(u8),
}

/// Decoded `PS_PROTECTED_SIGNER` (high 4 bits of `PS_PROTECTION`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtectionSigner {
    None,
    Authenticode,
    CodeGen,
    Antimalware,
    Lsa,
    Windows,
    WinTcb,
    WinSystem,
    App,
    Unknown(u8),
}

/// Decoded `PS_PROTECTION` bitfield for a process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessProtectionInfo {
    pub raw_level: u8,
    pub protection_type: ProtectionType,
    pub audit: bool,
    pub signer: ProtectionSigner,
}

impl ProcessProtectionInfo {
    pub const fn from_raw(level: u8) -> Self {
        let ptype = match level & 0x07 {
            0 => ProtectionType::None,
            1 => ProtectionType::ProtectedLight,
            2 => ProtectionType::Protected,
            v => ProtectionType::Unknown(v),
        };
        let audit = (level & 0x08) != 0;
        let signer = match level >> 4 {
            0 => ProtectionSigner::None,
            1 => ProtectionSigner::Authenticode,
            2 => ProtectionSigner::CodeGen,
            3 => ProtectionSigner::Antimalware,
            4 => ProtectionSigner::Lsa,
            5 => ProtectionSigner::Windows,
            6 => ProtectionSigner::WinTcb,
            7 => ProtectionSigner::WinSystem,
            8 => ProtectionSigner::App,
            v => ProtectionSigner::Unknown(v),
        };
        Self {
            raw_level: level,
            protection_type: ptype,
            audit,
            signer,
        }
    }

    pub const fn is_protected(self) -> bool {
        !matches!(self.protection_type, ProtectionType::None)
    }
}

/// System handle table entry from `SystemExtendedHandleInformation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SystemHandleEntry {
    pub pid: u32,
    pub handle_value: u64,
    pub object_address: u64,
    pub granted_access: u32,
    pub object_type_index: u16,
    pub handle_attributes: u32,
}

/// Token privilege entry on a target process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessPrivilegeInfo {
    pub name: String,
    pub enabled: bool,
    pub enabled_by_default: bool,
}

/// Target identity for elevated process launch via `VeltService`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElevatedIdentity {
    System,
    TrustedInstaller,
}

impl ElevatedIdentity {
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::System => 1,
            Self::TrustedInstaller => 2,
        }
    }

    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::System),
            2 => Some(Self::TrustedInstaller),
            _ => None,
        }
    }
}

/// Queries the `PS_PROTECTION` level of `pid` via `ProcessProtectionInformation` (61).
pub fn query_process_protection(pid: u32) -> Result<ProcessProtectionInfo, CoreError> {
    query_process_protection_for_instance(pid, None)
}

/// Queries the `PS_PROTECTION` level of `pid`, verifying `expected_create_time` on the
/// exact same opened process handle when provided to prevent PID-reuse races.
pub fn query_process_protection_for_instance(
    pid: u32,
    expected_create_time: Option<u64>,
) -> Result<ProcessProtectionInfo, CoreError> {
    let _dbg = acquire_privilege(SE_DEBUG_NAME);
    // SAFETY: OpenProcess returns a valid handle or Win32 error.
    let raw_proc = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .map_err(map_win32_err)?;
    // SAFETY: raw_proc is a newly opened owned handle.
    let proc = unsafe { OwnedHandle::from_raw_handle(raw_proc.0) };

    if let Some(expected) = expected_create_time {
        if expected == 0 {
            return Err(CoreError::Win32(ERROR_INVALID_PARAMETER.0));
        }
        let actual = query_handle_create_time(HANDLE(proc.as_raw_handle()))?;
        if actual != expected {
            return Err(CoreError::NotFound);
        }
    }

    let mut level = 0u8;
    let mut returned = 0u32;
    // SAFETY: proc is a valid process handle and `level` is a writable 1-byte buffer.
    let status = unsafe {
        NtQueryInformationProcess(
            HANDLE(proc.as_raw_handle()),
            PROCESS_PROTECTION_INFORMATION,
            (&raw mut level).cast(),
            size_of::<u8>() as u32,
            &mut returned,
        )
    };
    if status < 0 {
        return Err(if status == STATUS_ACCESS_DENIED {
            CoreError::AccessDenied
        } else {
            CoreError::NtStatus(status)
        });
    }
    Ok(ProcessProtectionInfo::from_raw(level))
}

/// Parses a raw `SYSTEM_HANDLE_INFORMATION_EX` buffer, optionally filtering by `filter_pid`.
pub(crate) fn parse_system_handles(
    buf: &[u8],
    filter_pid: Option<u32>,
) -> Result<Vec<SystemHandleEntry>, CoreError> {
    let header_size = size_of::<usize>() * 2;
    let entry_size = size_of::<SystemHandleTableEntryInfoExRaw>();
    if buf.len() < header_size {
        return Err(CoreError::Win32(ERROR_INVALID_DATA.0));
    }
    let count = usize::from_ne_bytes(buf[..size_of::<usize>()].try_into().unwrap());
    let required = header_size
        .checked_add(
            count
                .checked_mul(entry_size)
                .ok_or(CoreError::Win32(ERROR_INVALID_DATA.0))?,
        )
        .ok_or(CoreError::Win32(ERROR_INVALID_DATA.0))?;
    if required > buf.len() {
        return Err(CoreError::Win32(ERROR_INVALID_DATA.0));
    }

    let mut out = Vec::new();
    for i in 0..count {
        let off = header_size + i * entry_size;
        // SAFETY: `off + entry_size <= buf.len()` is verified above.
        let raw: SystemHandleTableEntryInfoExRaw =
            unsafe { std::ptr::read_unaligned(buf.as_ptr().add(off).cast()) };
        let Ok(pid) = u32::try_from(raw.unique_process_id) else {
            continue;
        };
        if let Some(target) = filter_pid
            && pid != target
        {
            continue;
        }
        out.push(SystemHandleEntry {
            pid,
            handle_value: raw.handle_value as u64,
            object_address: raw.object as u64,
            granted_access: raw.granted_access,
            object_type_index: raw.object_type_index,
            handle_attributes: raw.handle_attributes,
        });
    }
    Ok(out)
}

/// Enumerates open kernel handles system-wide (or filtered to a single `pid`).
pub fn enumerate_system_handles(
    filter_pid: Option<u32>,
) -> Result<Vec<SystemHandleEntry>, CoreError> {
    let mut buf = vec![0u8; 8 * 1024 * 1024];
    for _ in 0..12 {
        let len =
            u32::try_from(buf.len()).map_err(|_| CoreError::Win32(ERROR_NOT_ENOUGH_MEMORY.0))?;
        let mut returned = 0u32;
        // SAFETY: buf provides `len` writable bytes for SystemExtendedHandleInformation (64).
        let status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_EXTENDED_HANDLE_INFORMATION,
                buf.as_mut_ptr().cast(),
                len,
                &mut returned,
            )
        };
        if status == STATUS_INFO_LENGTH_MISMATCH {
            let ret = returned as usize;
            if ret > MAX_HANDLE_QUERY_BUFFER {
                return Err(CoreError::Win32(ERROR_NOT_ENOUGH_MEMORY.0));
            }
            let base = ret.max(buf.len().saturating_mul(2));
            let next_len = base.saturating_add(256 * 1024).min(MAX_HANDLE_QUERY_BUFFER);
            if next_len <= buf.len() {
                return Err(CoreError::Win32(ERROR_NOT_ENOUGH_MEMORY.0));
            }
            buf.resize(next_len, 0);
            continue;
        }
        if status < 0 {
            return Err(CoreError::NtStatus(status));
        }
        let valid_len = (returned as usize).min(buf.len());
        return parse_system_handles(&buf[..valid_len], filter_pid);
    }
    Err(CoreError::Win32(ERROR_NOT_ENOUGH_MEMORY.0))
}

fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn query_handle_create_time(proc: HANDLE) -> Result<u64, CoreError> {
    let mut create = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: proc is a valid process handle with PROCESS_QUERY_LIMITED_INFORMATION.
    unsafe { GetProcessTimes(proc, &mut create, &mut exit, &mut kernel, &mut user) }
        .map_err(map_win32_err)?;
    Ok(filetime_to_u64(create))
}

/// Returns the Windows FILETIME creation timestamp (100ns ticks) of process `pid`.
///
/// Used as a PID-reuse guard when calling [`close_remote_handle`].
pub fn query_process_create_time(pid: u32) -> Result<u64, CoreError> {
    let _dbg = acquire_privilege(SE_DEBUG_NAME);
    // SAFETY: OpenProcess returns a valid handle or Win32 error.
    let raw_proc = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .map_err(map_win32_err)?;
    // SAFETY: raw_proc is a newly opened owned handle.
    let proc = unsafe { OwnedHandle::from_raw_handle(raw_proc.0) };
    query_handle_create_time(HANDLE(proc.as_raw_handle()))
}

/// Best-effort user-mode forced handle close via `DUPLICATE_CLOSE_SOURCE` (zero custom
/// kernel driver by design).
///
/// Guards against PID reuse (`expected_create_time`) and target-process thread handle-value
/// reuse by suspending the target process with an RAII `ResumeProcessGuard` while verifying
/// `(handle_value, expected_object_address, expected_object_type_index)` in the system handle
/// table and invoking `DuplicateHandle(..., DUPLICATE_CLOSE_SOURCE)`. Note: without a custom
/// kernel driver, Windows user-mode APIs cannot atomically lock out an unrelated external
/// `PROCESS_DUP_HANDLE` caller.
///
/// Works for any non-protected process handle (File, Mutant, Event, Section, Key, etc.).
pub fn close_remote_handle(
    pid: u32,
    handle_value: u64,
    expected_create_time: u64,
    expected_object_address: u64,
    expected_object_type_index: u16,
) -> Result<(), CoreError> {
    if pid == 0 || pid == 4 || pid == std::process::id() {
        return Err(CoreError::AccessDenied);
    }
    if expected_create_time == 0 || expected_object_address == 0 {
        return Err(CoreError::Win32(ERROR_INVALID_PARAMETER.0));
    }
    let _dbg = acquire_privilege(SE_DEBUG_NAME);
    // SAFETY: Opening with DUP_HANDLE + SUSPEND_RESUME + QUERY_LIMITED_INFORMATION so creation
    // time verification, temporary suspension, object-identity verification, and DuplicateHandle
    // all operate on the exact same process object without handle-value reuse races.
    let raw_proc = unsafe {
        OpenProcess(
            PROCESS_DUP_HANDLE | PROCESS_SUSPEND_RESUME | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        )
    }
    .map_err(map_win32_err)?;
    // SAFETY: raw_proc is a newly opened owned handle.
    let proc = unsafe { OwnedHandle::from_raw_handle(raw_proc.0) };
    let proc_handle = HANDLE(proc.as_raw_handle());

    let actual_create_time = query_handle_create_time(proc_handle)?;
    if actual_create_time != expected_create_time {
        return Err(CoreError::NotFound);
    }

    // Freeze all threads in the target process so no thread can close and reuse `handle_value`
    // between object-identity verification and DUPLICATE_CLOSE_SOURCE. RAII guard guarantees
    // NtResumeProcess runs on every exit path (including errors and panics).
    struct ResumeProcessGuard(HANDLE);
    impl Drop for ResumeProcessGuard {
        fn drop(&mut self) {
            let _ = crate::nt::resume(self.0);
        }
    }
    crate::nt::suspend(proc_handle)?;
    let _resume_guard = ResumeProcessGuard(proc_handle);

    // While the target process is suspended, verify the handle slot still points to the exact
    // same kernel object address and object type index before closing it.
    let live_handles = enumerate_system_handles(Some(pid))?;
    let identity_matches = live_handles.iter().any(|entry| {
        entry.handle_value == handle_value
            && entry.object_address == expected_object_address
            && entry.object_type_index == expected_object_type_index
    });
    if !identity_matches {
        return Err(CoreError::NotFound);
    }

    let source_handle = HANDLE(handle_value as usize as *mut c_void);
    // SAFETY: Passing NULL target process + NULL target handle with DUPLICATE_CLOSE_SOURCE
    // closes only `source_handle` in `proc` without leaking a local duplicate.
    unsafe {
        DuplicateHandle(
            proc_handle,
            source_handle,
            HANDLE::default(),
            std::ptr::null_mut(),
            0,
            false,
            DUPLICATE_CLOSE_SOURCE,
        )
    }
    .map_err(map_win32_err)
}

/// Lists all privileges present on `pid`'s primary access token.
pub fn list_process_privileges(pid: u32) -> Result<Vec<ProcessPrivilegeInfo>, CoreError> {
    list_process_privileges_for_instance(pid, None)
}

/// Lists all privileges present on `pid`'s primary access token, verifying
/// `expected_create_time` on the exact same opened process handle when provided.
pub fn list_process_privileges_for_instance(
    pid: u32,
    expected_create_time: Option<u64>,
) -> Result<Vec<ProcessPrivilegeInfo>, CoreError> {
    let _dbg = acquire_privilege(SE_DEBUG_NAME);
    // SAFETY: OpenProcessToken requires PROCESS_QUERY_INFORMATION (which also grants GetProcessTimes).
    let raw_proc =
        unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, false, pid) }.map_err(map_win32_err)?;
    // SAFETY: raw_proc is a newly opened owned handle.
    let proc = unsafe { OwnedHandle::from_raw_handle(raw_proc.0) };
    if let Some(expected) = expected_create_time {
        if expected == 0 {
            return Err(CoreError::Win32(ERROR_INVALID_PARAMETER.0));
        }
        let actual = query_handle_create_time(HANDLE(proc.as_raw_handle()))?;
        if actual != expected {
            return Err(CoreError::NotFound);
        }
    }
    let token = crate::process::open_process_token(HANDLE(proc.as_raw_handle()), TOKEN_QUERY)?;

    let mut needed = 0u32;
    // SAFETY: Querying required buffer length for TokenPrivileges.
    if let Err(err) = unsafe {
        GetTokenInformation(
            HANDLE(token.as_raw_handle()),
            TokenPrivileges,
            None,
            0,
            &mut needed,
        )
    } {
        let code = err.code().0 as u32 & 0xffff;
        if code != ERROR_INSUFFICIENT_BUFFER.0 {
            return Err(map_win32_err(err));
        }
    }
    if needed == 0 {
        return Err(CoreError::Win32(ERROR_INVALID_DATA.0));
    }
    let mut buf = vec![0u8; needed as usize];
    let mut returned = 0u32;
    // SAFETY: buf has `needed` writable bytes for TOKEN_PRIVILEGES.
    unsafe {
        GetTokenInformation(
            HANDLE(token.as_raw_handle()),
            TokenPrivileges,
            Some(buf.as_mut_ptr().cast()),
            needed,
            &mut returned,
        )
    }
    .map_err(map_win32_err)?;

    let valid = (returned as usize).min(buf.len());
    if valid < size_of::<u32>() {
        return Err(CoreError::Win32(ERROR_INVALID_DATA.0));
    }
    let count = u32::from_le_bytes(buf[0..4].try_into().unwrap()) as usize;
    let entry_size = size_of::<LUID_AND_ATTRIBUTES>();
    let required = size_of::<u32>()
        .checked_add(
            count
                .checked_mul(entry_size)
                .ok_or(CoreError::Win32(ERROR_INVALID_DATA.0))?,
        )
        .ok_or(CoreError::Win32(ERROR_INVALID_DATA.0))?;
    if required > valid {
        return Err(CoreError::Win32(ERROR_INVALID_DATA.0));
    }

    let mut out = Vec::with_capacity(count);
    let mut name_buf = vec![0u16; 128];
    for i in 0..count {
        let off = size_of::<u32>() + i * entry_size;
        // SAFETY: `off + entry_size <= valid` is verified above.
        let la: LUID_AND_ATTRIBUTES =
            unsafe { std::ptr::read_unaligned(buf.as_ptr().add(off).cast()) };
        let name = lookup_privilege_name(&la.Luid, &mut name_buf);
        out.push(ProcessPrivilegeInfo {
            name,
            enabled: (la.Attributes.0 & SE_PRIVILEGE_ENABLED.0) != 0,
            enabled_by_default: (la.Attributes.0 & SE_PRIVILEGE_ENABLED_BY_DEFAULT.0) != 0,
        });
    }
    out.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

fn lookup_privilege_name(luid: &LUID, buf: &mut Vec<u16>) -> String {
    let mut len = buf.len() as u32;
    // SAFETY: buf provides `len` writable UTF-16 code units.
    let res = unsafe { LookupPrivilegeNameW(None, luid, Some(PWSTR(buf.as_mut_ptr())), &mut len) };
    if let Err(err) = res {
        if err.code().0 as u32 & 0xffff == ERROR_INSUFFICIENT_BUFFER.0 && len > 0 && len <= 1024 {
            buf.resize(len as usize + 1, 0);
            let mut retry_len = buf.len() as u32;
            // SAFETY: buf was resized to hold `retry_len` UTF-16 code units.
            if unsafe {
                LookupPrivilegeNameW(None, luid, Some(PWSTR(buf.as_mut_ptr())), &mut retry_len)
            }
            .is_ok()
            {
                return String::from_utf16_lossy(&buf[..retry_len as usize]);
            }
        }
        return format!("LUID({}:{})", luid.HighPart, luid.LowPart);
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

/// Enables or disables a named privilege (e.g. `"SeDebugPrivilege"`) on `pid`.
pub fn set_process_privilege(
    pid: u32,
    privilege_name: &str,
    enabled: bool,
) -> Result<(), CoreError> {
    set_process_privilege_inner(pid, None, privilege_name, enabled)
}

/// Enables or disables a named privilege on `pid`, atomically verifying
/// `expected_create_time` on the exact same opened process handle before opening
/// its primary token and adjusting privileges.
pub fn set_process_privilege_for_instance(
    pid: u32,
    expected_create_time: u64,
    privilege_name: &str,
    enabled: bool,
) -> Result<(), CoreError> {
    if expected_create_time == 0 {
        return Err(CoreError::Win32(ERROR_INVALID_PARAMETER.0));
    }
    set_process_privilege_inner(pid, Some(expected_create_time), privilege_name, enabled)
}

fn set_process_privilege_inner(
    pid: u32,
    expected_create_time: Option<u64>,
    privilege_name: &str,
    enabled: bool,
) -> Result<(), CoreError> {
    let _dbg = acquire_privilege(SE_DEBUG_NAME);
    // SAFETY: OpenProcessToken requires PROCESS_QUERY_INFORMATION (which also grants GetProcessTimes).
    let raw_proc =
        unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, false, pid) }.map_err(map_win32_err)?;
    // SAFETY: raw_proc is a newly opened owned handle.
    let proc = unsafe { OwnedHandle::from_raw_handle(raw_proc.0) };
    if let Some(expected) = expected_create_time {
        let actual = query_handle_create_time(HANDLE(proc.as_raw_handle()))?;
        if actual != expected {
            return Err(CoreError::NotFound);
        }
    }
    let token = crate::process::open_process_token(
        HANDLE(proc.as_raw_handle()),
        TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
    )?;

    let wide_name = HSTRING::from(privilege_name);
    let mut luid = LUID::default();
    // SAFETY: wide_name is a valid NUL-terminated UTF-16 string.
    unsafe { LookupPrivilegeValueW(None, PCWSTR(wide_name.as_ptr()), &mut luid) }
        .map_err(map_win32_err)?;

    let tp = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: luid,
            Attributes: if enabled {
                SE_PRIVILEGE_ENABLED
            } else {
                Default::default()
            },
        }],
    };
    // SAFETY: token has TOKEN_ADJUST_PRIVILEGES and tp points to a 1-element struct.
    unsafe {
        AdjustTokenPrivileges(
            HANDLE(token.as_raw_handle()),
            false,
            Some(&tp),
            0,
            None,
            None,
        )
    }
    .map_err(map_win32_err)?;
    // SAFETY: reading thread-local Win32 error immediately after AdjustTokenPrivileges.
    if unsafe { GetLastError() } == ERROR_NOT_ALL_ASSIGNED {
        return Err(CoreError::AccessDenied);
    }
    Ok(())
}

struct ScHandleGuard(SC_HANDLE);
impl Drop for ScHandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: self.0 is an owned service control handle.
            let _ = unsafe { CloseServiceHandle(self.0) };
        }
    }
}

fn ensure_trusted_installer_pid() -> Result<u32, CoreError> {
    // SAFETY: Connecting to local SCM with SC_MANAGER_CONNECT.
    let scm = ScHandleGuard(
        unsafe { OpenSCManagerW(None, None, SC_MANAGER_CONNECT) }.map_err(map_win32_err)?,
    );
    // SAFETY: Opening TrustedInstaller service with start & status query rights.
    let svc = ScHandleGuard(
        unsafe {
            OpenServiceW(
                scm.0,
                w!("TrustedInstaller"),
                SERVICE_QUERY_STATUS | SERVICE_START,
            )
        }
        .map_err(map_win32_err)?,
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut start_attempted = false;
    loop {
        let mut ssp = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0u32;
        // SAFETY: ssp is a writable SERVICE_STATUS_PROCESS buffer.
        let slice = unsafe {
            std::slice::from_raw_parts_mut(
                (&raw mut ssp).cast::<u8>(),
                size_of::<SERVICE_STATUS_PROCESS>(),
            )
        };
        // SAFETY: svc.0 is a valid service handle and slice matches SERVICE_STATUS_PROCESS.
        unsafe { QueryServiceStatusEx(svc.0, SC_STATUS_PROCESS_INFO, Some(slice), &mut needed) }
            .map_err(map_win32_err)?;

        if ssp.dwCurrentState == SERVICE_RUNNING && ssp.dwProcessId != 0 {
            return Ok(ssp.dwProcessId);
        }
        if !start_attempted {
            start_attempted = true;
            // SAFETY: Starting TrustedInstaller service on demand.
            let _ = unsafe { StartServiceW(svc.0, None) };
        }
        if Instant::now() >= deadline {
            return Err(CoreError::AccessDenied);
        }
        thread::sleep(Duration::from_millis(100));
    }
}

struct OwnedEnvBlock(*mut c_void);
impl Drop for OwnedEnvBlock {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: self.0 was allocated by CreateEnvironmentBlock.
            let _ = unsafe { DestroyEnvironmentBlock(self.0) };
        }
    }
}

fn is_token_local_system(token: HANDLE) -> bool {
    let mut needed = 0u32;
    // SAFETY: Querying required size for TokenUser.
    let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed) };
    if needed < size_of::<TOKEN_USER>() as u32 {
        return false;
    }
    let mut buf = vec![0u8; needed as usize];
    let mut returned = 0u32;
    // SAFETY: buf has `needed` writable bytes for TOKEN_USER.
    if unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            needed,
            &mut returned,
        )
    }
    .is_err()
    {
        return false;
    }
    // SAFETY: returned >= size_of::<TOKEN_USER>() checked above.
    let user: TOKEN_USER = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast()) };
    if user.User.Sid.is_invalid() {
        return false;
    }
    // SAFETY: user.User.Sid points into `buf` which is live for this call.
    unsafe { IsWellKnownSid(user.User.Sid, WinLocalSystemSid) }.as_bool()
}

fn query_token_session_id(token: HANDLE) -> Result<u32, CoreError> {
    let mut session_id = 0u32;
    let mut returned = 0u32;
    // SAFETY: session_id is a 4-byte writable buffer for TokenSessionId.
    unsafe {
        GetTokenInformation(
            token,
            TokenSessionId,
            Some((&raw mut session_id).cast()),
            size_of::<u32>() as u32,
            &mut returned,
        )
    }
    .map_err(map_win32_err)?;
    Ok(session_id)
}

fn acquire_local_system_token() -> Result<OwnedHandle, CoreError> {
    // SAFETY: Current process pseudo-handle.
    let current = unsafe { GetCurrentProcess() };
    let self_token = crate::process::open_process_token(current, TOKEN_DUPLICATE | TOKEN_QUERY)?;
    if is_token_local_system(HANDLE(self_token.as_raw_handle())) {
        return Ok(self_token);
    }

    // Fallback for elevated Administrator callers outside VeltService: locate an
    // always-running LocalSystem service host and verify its TokenUser == S-1-5-18.
    // SAFETY: Connecting to local SCM with SC_MANAGER_CONNECT.
    let scm = ScHandleGuard(
        unsafe { OpenSCManagerW(None, None, SC_MANAGER_CONNECT) }.map_err(map_win32_err)?,
    );
    for svc_name in [w!("DcomLaunch"), w!("PlugPlay"), w!("Power")] {
        // SAFETY: Opening built-in LocalSystem service with query rights.
        let Ok(svc_raw) = (unsafe { OpenServiceW(scm.0, svc_name, SERVICE_QUERY_STATUS) }) else {
            continue;
        };
        let svc = ScHandleGuard(svc_raw);
        let mut ssp = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0u32;
        // SAFETY: ssp is a writable SERVICE_STATUS_PROCESS buffer.
        let slice = unsafe {
            std::slice::from_raw_parts_mut(
                (&raw mut ssp).cast::<u8>(),
                size_of::<SERVICE_STATUS_PROCESS>(),
            )
        };
        // SAFETY: svc.0 is a valid service handle.
        if unsafe { QueryServiceStatusEx(svc.0, SC_STATUS_PROCESS_INFO, Some(slice), &mut needed) }
            .is_err()
            || ssp.dwCurrentState != SERVICE_RUNNING
            || ssp.dwProcessId == 0
        {
            continue;
        }
        // SAFETY: OpenProcessToken requires PROCESS_QUERY_INFORMATION.
        let Ok(raw_proc) =
            (unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, false, ssp.dwProcessId) })
        else {
            continue;
        };
        // SAFETY: raw_proc is a newly opened owned handle.
        let proc = unsafe { OwnedHandle::from_raw_handle(raw_proc.0) };
        let Ok(tok) = crate::process::open_process_token(
            HANDLE(proc.as_raw_handle()),
            TOKEN_DUPLICATE | TOKEN_QUERY,
        ) else {
            continue;
        };
        if is_token_local_system(HANDLE(tok.as_raw_handle())) {
            return Ok(tok);
        }
    }

    Err(CoreError::AccessDenied)
}

/// Launches `exe_path` with optional `args` under `LocalSystem` or `TrustedInstaller` token
/// in `target_session_id` (or the active console session when `None`).
///
/// Intended to be executed from `VeltService` (`LocalSystem`) or an elevated administrator
/// process holding `SeDebugPrivilege` and `SeImpersonatePrivilege`. Returns the new PID.
pub fn launch_as_identity(
    identity: ElevatedIdentity,
    exe_path: &str,
    args: &str,
    target_session_id: Option<u32>,
) -> Result<u32, CoreError> {
    if exe_path.trim().is_empty() {
        return Err(CoreError::Win32(ERROR_INVALID_DATA.0));
    }
    let _g_dbg = acquire_privilege(SE_DEBUG_NAME);
    let _g_imp = acquire_privilege(SE_IMPERSONATE_NAME);
    let _g_assign = acquire_privilege(SE_ASSIGNPRIMARYTOKEN_NAME);
    let _g_quota = acquire_privilege(SE_INCREASE_QUOTA_NAME);
    let _g_tcb = acquire_privilege(SE_TCB_NAME);

    let source_token = match identity {
        ElevatedIdentity::TrustedInstaller => {
            let ti_pid = ensure_trusted_installer_pid()?;
            // SAFETY: OpenProcessToken requires PROCESS_QUERY_INFORMATION on the target process.
            let raw_proc = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, false, ti_pid) }
                .map_err(map_win32_err)?;
            // SAFETY: raw_proc is a newly opened owned handle.
            let proc = unsafe { OwnedHandle::from_raw_handle(raw_proc.0) };
            crate::process::open_process_token(
                HANDLE(proc.as_raw_handle()),
                TOKEN_DUPLICATE | TOKEN_QUERY,
            )?
        }
        ElevatedIdentity::System => acquire_local_system_token()?,
    };

    let mut dup_raw = HANDLE::default();
    let desired = TOKEN_ASSIGN_PRIMARY
        | TOKEN_DUPLICATE
        | TOKEN_QUERY
        | TOKEN_ADJUST_DEFAULT
        | TOKEN_ADJUST_SESSIONID;
    // SAFETY: source_token has TOKEN_DUPLICATE and dup_raw receives the primary token.
    unsafe {
        DuplicateTokenEx(
            HANDLE(source_token.as_raw_handle()),
            desired,
            None,
            SecurityImpersonation,
            TokenPrimary,
            &mut dup_raw,
        )
    }
    .map_err(map_win32_err)?;
    // SAFETY: dup_raw is a newly duplicated owned token handle.
    let primary_token = unsafe { OwnedHandle::from_raw_handle(dup_raw.0) };

    // Resolve interactive target session so processes launched from Session 0 VeltService
    // appear on the authorized caller's desktop instead of invisible Session 0.
    let desired_session = match target_session_id {
        Some(sid) => Some(sid),
        None => {
            // SAFETY: WTSGetActiveConsoleSessionId returns 0xFFFF_FFFF if no console session.
            let active = unsafe { WTSGetActiveConsoleSessionId() };
            if active != u32::MAX {
                Some(active)
            } else {
                None
            }
        }
    };
    if let Some(target_sid) = desired_session {
        let current_sid = query_token_session_id(HANDLE(primary_token.as_raw_handle())).ok();
        if current_sid != Some(target_sid) {
            // SAFETY: Setting TokenSessionId on the duplicated primary token.
            unsafe {
                SetTokenInformation(
                    HANDLE(primary_token.as_raw_handle()),
                    TokenSessionId,
                    (&raw const target_sid).cast(),
                    size_of::<u32>() as u32,
                )
            }
            .map_err(map_win32_err)?;
        }
    }

    // Build an environment block matching the target SYSTEM/TrustedInstaller token.
    // Fail explicitly rather than silently inheriting the service process environment.
    let mut env_ptr: *mut c_void = std::ptr::null_mut();
    // SAFETY: Creating a fresh environment block for `primary_token` (inherit=false).
    unsafe {
        CreateEnvironmentBlock(
            &mut env_ptr,
            Some(HANDLE(primary_token.as_raw_handle())),
            false,
        )
    }
    .map_err(map_win32_err)?;
    if env_ptr.is_null() {
        return Err(CoreError::Win32(ERROR_INVALID_DATA.0));
    }
    let env_guard = OwnedEnvBlock(env_ptr);

    let app_w = HSTRING::from(exe_path.trim());
    let mut cmd_w: Vec<u16> = if args.trim().is_empty() {
        format!("\"{}\"", exe_path.trim())
    } else {
        format!("\"{}\" {}", exe_path.trim(), args.trim())
    }
    .encode_utf16()
    .chain(std::iter::once(0))
    .collect();

    let mut desktop_w: Vec<u16> = "winsta0\\default"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let si = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        lpDesktop: PWSTR(desktop_w.as_mut_ptr()),
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();
    let env_opt = Some(env_guard.0 as *const c_void);
    let creation_flags = CREATE_NEW_CONSOLE | CREATE_UNICODE_ENVIRONMENT;

    // Prefer CreateProcessAsUserW (standard LocalSystem service path); fall back to
    // CreateProcessWithTokenW when invoked by an Admin lacking SeAssignPrimaryTokenPrivilege.
    // SAFETY: primary_token, app_w, cmd_w, desktop_w, and env_opt are valid for the call.
    let as_user_res = unsafe {
        CreateProcessAsUserW(
            Some(HANDLE(primary_token.as_raw_handle())),
            PCWSTR(app_w.as_ptr()),
            Some(PWSTR(cmd_w.as_mut_ptr())),
            None,
            None,
            false,
            creation_flags,
            env_opt,
            PCWSTR::null(),
            &si,
            &mut pi,
        )
    };
    if let Err(err) = as_user_res {
        let code = err.code().0 as u32 & 0xffff;
        if code == ERROR_PRIVILEGE_NOT_HELD.0 {
            // SAFETY: Fallback for elevated Admin callers with SeImpersonatePrivilege.
            unsafe {
                CreateProcessWithTokenW(
                    HANDLE(primary_token.as_raw_handle()),
                    LOGON_WITH_PROFILE,
                    PCWSTR(app_w.as_ptr()),
                    Some(PWSTR(cmd_w.as_mut_ptr())),
                    creation_flags,
                    env_opt,
                    PCWSTR::null(),
                    &si,
                    &mut pi,
                )
            }
            .map_err(map_win32_err)?;
        } else {
            return Err(map_win32_err(err));
        }
    }

    let new_pid = pi.dwProcessId;
    if !pi.hThread.is_invalid() {
        // SAFETY: pi.hThread is an owned handle returned by CreateProcessWithTokenW.
        drop(unsafe { OwnedHandle::from_raw_handle(pi.hThread.0) });
    }
    if !pi.hProcess.is_invalid() {
        // SAFETY: pi.hProcess is an owned handle returned by CreateProcessWithTokenW.
        drop(unsafe { OwnedHandle::from_raw_handle(pi.hProcess.0) });
    }
    Ok(new_pid)
}

fn map_win32_err(err: windows::core::Error) -> CoreError {
    let code = err.code().0 as u32 & 0xffff;
    if code == ERROR_ACCESS_DENIED.0 {
        CoreError::AccessDenied
    } else {
        CoreError::Win32(code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_protection_decodes_ppl_type_audit_and_signer_bits() {
        let unprotected = ProcessProtectionInfo::from_raw(0x00);
        assert!(!unprotected.is_protected());
        assert_eq!(unprotected.protection_type, ProtectionType::None);
        assert_eq!(unprotected.signer, ProtectionSigner::None);

        // WinTcb-Light = (6 << 4) | 1 = 0x61
        let wintcb_light = ProcessProtectionInfo::from_raw(0x61);
        assert!(wintcb_light.is_protected());
        assert_eq!(wintcb_light.protection_type, ProtectionType::ProtectedLight);
        assert!(!wintcb_light.audit);
        assert_eq!(wintcb_light.signer, ProtectionSigner::WinTcb);

        // Antimalware-Light with audit bit = (3 << 4) | 0x08 | 1 = 0x39
        let am_light = ProcessProtectionInfo::from_raw(0x39);
        assert_eq!(am_light.protection_type, ProtectionType::ProtectedLight);
        assert!(am_light.audit);
        assert_eq!(am_light.signer, ProtectionSigner::Antimalware);
    }

    #[test]
    fn system_handle_ex_x64_abi_layout_and_parser() {
        #[cfg(target_pointer_width = "64")]
        {
            assert_eq!(size_of::<SystemHandleTableEntryInfoExRaw>(), 40);
            assert_eq!(
                std::mem::offset_of!(SystemHandleTableEntryInfoExRaw, unique_process_id),
                8
            );
            assert_eq!(
                std::mem::offset_of!(SystemHandleTableEntryInfoExRaw, handle_value),
                16
            );
            assert_eq!(
                std::mem::offset_of!(SystemHandleTableEntryInfoExRaw, granted_access),
                24
            );
            assert_eq!(
                std::mem::offset_of!(SystemHandleTableEntryInfoExRaw, object_type_index),
                30
            );
            assert_eq!(
                std::mem::offset_of!(SystemHandleTableEntryInfoExRaw, handle_attributes),
                32
            );
        }

        let header = size_of::<usize>() * 2;
        let entry = size_of::<SystemHandleTableEntryInfoExRaw>();
        let mut buf = vec![0u8; header + entry * 2];
        buf[..size_of::<usize>()].copy_from_slice(&2usize.to_ne_bytes());

        let e0 = SystemHandleTableEntryInfoExRaw {
            object: 0xffff_1234,
            unique_process_id: 1000,
            handle_value: 0x44,
            granted_access: 0x001f_0001,
            creator_back_trace_index: 0,
            object_type_index: 37,
            handle_attributes: 2,
            reserved: 0,
        };
        let e1 = SystemHandleTableEntryInfoExRaw {
            object: 0xffff_5678,
            unique_process_id: 2000,
            handle_value: 0x88,
            granted_access: 0x0012_019f,
            creator_back_trace_index: 0,
            object_type_index: 15,
            handle_attributes: 0,
            reserved: 0,
        };
        // SAFETY: Writing POD structs into a properly sized byte buffer.
        unsafe {
            std::ptr::write_unaligned(buf.as_mut_ptr().add(header).cast(), e0);
            std::ptr::write_unaligned(buf.as_mut_ptr().add(header + entry).cast(), e1);
        }

        let all = parse_system_handles(&buf, None).unwrap();
        assert_eq!(all.len(), 2);
        let filtered = parse_system_handles(&buf, Some(2000)).unwrap();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].handle_value, 0x88);
        assert_eq!(filtered[0].object_type_index, 15);
    }

    #[test]
    fn live_queries_work_on_current_process() {
        let pid = std::process::id();
        let prot = query_process_protection(pid).expect("current process protection query");
        assert!(!prot.is_protected());

        let privs = list_process_privileges(pid).expect("current process privileges");
        assert!(!privs.is_empty());

        let handles = enumerate_system_handles(Some(pid)).expect("current process handles");
        assert!(!handles.is_empty());
    }
}
