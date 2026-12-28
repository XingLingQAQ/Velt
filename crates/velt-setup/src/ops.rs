//! Filesystem, service, and IFEO install/uninstall operations for the installer.
use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, FILETIME, HANDLE, HWND, MAX_PATH,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize, IPersistFile,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_SET_VALUE, KEY_WOW64_64KEY,
    REG_DWORD, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE, RegCloseKey,
    RegCreateKeyExW, RegDeleteKeyW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Programs, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog,
    IFileOpenDialog, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, SIGDN_FILESYSPATH,
    ShellExecuteW, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, SW_SHOWNORMAL};
use windows_core::{GUID, Interface, PCWSTR, PWSTR, w};

use crate::config::{
    APP_NAME, RUN_REG_SUBKEY, TASKMGR_IFEO_SUBKEY, UNINSTALL_REG_SUBKEY, UninstallEntry,
    build_uninstall_entry, format_ifeo_debugger_command, format_quoted_command,
    is_velt_ifeo_debugger, normalize_install_dir, validate_install_dir,
};
use crate::payload;
#[path = "maintenance.rs"]
mod maintenance;
#[path = "retry.rs"]
mod retry;
#[cfg(test)]
#[path = "retry_tests.rs"]
mod retry_tests;

#[path = "../../velt-core/src/file_ops.rs"]
mod file_ops;

#[derive(Debug, Clone)]
pub struct InstallOptions {
    pub install_dir: String,
    pub desktop_shortcut: bool,
    pub start_menu_shortcut: bool,
    pub autostart: bool,
    pub replace_taskmgr: bool,
}

#[derive(Debug, Clone)]
pub struct UninstallOptions {
    pub install_dir: String,
    pub delete_user_data: bool,
}

pub fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn reg_sz_bytes(s: &str) -> Vec<u8> {
    to_wide(s).into_iter().flat_map(u16::to_le_bytes).collect()
}

fn decode_reg_sz(buf: &[u8]) -> Option<String> {
    if buf.len() < 2 || !buf.len().is_multiple_of(2) {
        return None;
    }
    let words: Vec<u16> = buf
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let end = words.iter().position(|&w| w == 0)?;
    if words[end..].iter().any(|word| *word != 0) {
        return None;
    }
    String::from_utf16(&words[..end]).ok()
}

struct RegHandle(HKEY);

impl Drop for RegHandle {
    fn drop(&mut self) {
        // SAFETY: self.0 is an open registry key handle owned by this wrapper.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

fn open_reg_key(root: HKEY, subkey: &str, access: u32) -> Result<Option<RegHandle>, String> {
    let wide = to_wide(subkey);
    let mut hkey = HKEY::default();
    // SAFETY: wide is NUL-terminated UTF-16; hkey receives the opened handle.
    let status = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(wide.as_ptr()),
            Some(0),
            windows::Win32::System::Registry::REG_SAM_FLAGS(access),
            &mut hkey,
        )
    };
    if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
        return Ok(None);
    }
    status.ok().map_err(|e| e.to_string())?;
    Ok(Some(RegHandle(hkey)))
}

fn create_reg_key(root: HKEY, subkey: &str) -> Result<RegHandle, String> {
    create_reg_key_with_access(root, subkey, (KEY_SET_VALUE | KEY_QUERY_VALUE).0)
}

fn create_reg_key_with_access(root: HKEY, subkey: &str, access: u32) -> Result<RegHandle, String> {
    let wide = to_wide(subkey);
    let mut hkey = HKEY::default();
    // SAFETY: wide is NUL-terminated UTF-16; hkey receives the created/opened handle.
    let status = unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR(wide.as_ptr()),
            Some(0),
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            windows::Win32::System::Registry::REG_SAM_FLAGS(access),
            None,
            &mut hkey,
            None,
        )
    };
    status.ok().map(|_| RegHandle(hkey)).map_err(|e| {
        format!(
            "{}{subkey}: {e}",
            crate::i18n::strings().ops_reg_open_prefix
        )
    })
}

fn query_reg_sz(root: HKEY, subkey: &str, name: &str) -> Result<Option<String>, String> {
    let Some(key) = open_reg_key(root, subkey, (KEY_QUERY_VALUE | KEY_WOW64_64KEY).0)? else {
        return Ok(None);
    };
    query_reg_sz_from_key(&key, name)
}

fn query_reg_sz_from_key(key: &RegHandle, name: &str) -> Result<Option<String>, String> {
    let wname = to_wide(name);
    let mut reg_type = REG_VALUE_TYPE::default();
    let mut size = 0u32;
    // SAFETY: The live key and terminated name query the value's required byte count.
    let status = unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR(wname.as_ptr()),
            None,
            Some(&mut reg_type),
            None,
            Some(&mut size),
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    status.ok().map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; size as usize];
    // SAFETY: buf is writable for the queried size; concurrent growth returns an error.
    unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR(wname.as_ptr()),
            None,
            Some(&mut reg_type),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        )
    }
    .ok()
    .map_err(|e| e.to_string())?;
    let bytes = buf
        .get(..size as usize)
        .ok_or(crate::i18n::strings().ops_reg_read_startup_failed)?;
    decode_owned_reg_string(reg_type, bytes).map(Some)
}

fn decode_owned_reg_string(kind: REG_VALUE_TYPE, bytes: &[u8]) -> Result<String, String> {
    let msg = crate::i18n::strings().ops_reg_unrecognized_setting;
    if kind != REG_SZ && kind != REG_EXPAND_SZ {
        return Err(msg.into());
    }
    decode_reg_sz(bytes).ok_or_else(|| msg.into())
}

fn set_reg_sz(key: &RegHandle, name: &str, value: &str) -> Result<(), String> {
    let wname = to_wide(name);
    let bytes = reg_sz_bytes(value);
    // SAFETY: wname is NUL-terminated UTF-16 and bytes is valid REG_SZ payload.
    let status =
        unsafe { RegSetValueExW(key.0, PCWSTR(wname.as_ptr()), Some(0), REG_SZ, Some(&bytes)) };
    status.ok().map_err(|e| {
        let s = crate::i18n::strings();
        format!("{}{name}{}{e}", s.ops_reg_write_prefix, s.ops_reg_write_mid)
    })
}

fn set_reg_dword(key: &RegHandle, name: &str, value: u32) -> Result<(), String> {
    let wname = to_wide(name);
    let bytes = value.to_le_bytes();
    // SAFETY: wname is NUL-terminated UTF-16 and bytes is a 4-byte REG_DWORD.
    let status = unsafe {
        RegSetValueExW(
            key.0,
            PCWSTR(wname.as_ptr()),
            Some(0),
            REG_DWORD,
            Some(&bytes),
        )
    };
    status.ok().map_err(|e| {
        let s = crate::i18n::strings();
        format!("{}{name}{}{e}", s.ops_reg_write_prefix, s.ops_reg_write_mid)
    })
}

fn delete_reg_key(root: HKEY, subkey: &str) -> Result<(), String> {
    let wsub = to_wide(subkey);
    // SAFETY: wsub is NUL-terminated UTF-16.
    let status = unsafe { RegDeleteKeyW(root, PCWSTR(wsub.as_ptr())) };
    if status.is_ok() || status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
        Ok(())
    } else {
        status.ok().map_err(|e| {
            let s = crate::i18n::strings();
            format!(
                "{}{subkey}{}{e}",
                s.ops_reg_delete_prefix, s.ops_reg_delete_mid
            )
        })
    }
}

fn registered_installation() -> Result<Option<String>, String> {
    let s = crate::i18n::strings();
    let Some(key) = open_reg_key(HKEY_LOCAL_MACHINE, UNINSTALL_REG_SUBKEY, KEY_QUERY_VALUE.0)?
    else {
        return Ok(None);
    };
    let read = |name| {
        query_reg_sz_from_key(&key, name)?.ok_or_else(|| {
            format!(
                "{}{name}{}",
                s.ops_reg_missing_field_prefix, s.ops_reg_missing_field_suffix
            )
        })
    };
    let location = read("InstallLocation")?;
    validate_install_dir(&location)?;
    let owner = normalize_install_dir(&location);
    let uninstall = read("UninstallString")?;
    let legacy = format!(
        "\"{}\" --uninstall",
        Path::new(&owner).join("uninstall.exe").display()
    );
    let expected = build_uninstall_entry(&owner, 0);
    if read("DisplayName")? != APP_NAME
        || read("Publisher")? != expected.publisher
        || !(uninstall.eq_ignore_ascii_case(&legacy)
            || uninstall.eq_ignore_ascii_case(&expected.uninstall_string))
    {
        return Err(s.ops_reg_uninstall_mismatch.into());
    }
    Ok(Some(owner))
}

pub fn detect_installed_dir() -> Option<String> {
    let current = std::env::current_exe().ok()?;
    if current
        .file_name()?
        .to_str()?
        .eq_ignore_ascii_case("uninstall.exe")
    {
        return current.parent()?.to_str().map(str::to_owned);
    }
    // A hint only; every write validates the full registration again.
    registered_installation().ok().flatten()
}

pub fn is_installed_at(install_dir: &str) -> bool {
    validate_install_dir(install_dir).is_ok()
        && registered_installation()
            .ok()
            .flatten()
            .is_some_and(|registered| {
                registered.eq_ignore_ascii_case(&normalize_install_dir(install_dir))
            })
}

fn confirm_account() -> Result<(), String> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows::Win32::Security::{
        EqualSid, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows::Win32::UI::WindowsAndMessaging::GetShellWindow;
    fn user(process: HANDLE) -> windows_core::Result<Vec<usize>> {
        // SAFETY: the token out-parameter is initialized on success. The
        // aligned 1 KiB buffer covers TOKEN_USER plus a maximum-length SID.
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(process, TOKEN_QUERY, &mut token)?;
            let _token = OwnedHandle::from_raw_handle(token.0);
            let mut bytes = vec![0usize; 1024 / size_of::<usize>()];
            let mut needed = 0;
            GetTokenInformation(
                token,
                TokenUser,
                Some(bytes.as_mut_ptr().cast()),
                1024,
                &mut needed,
            )?;
            Ok(bytes)
        }
    }
    let blocked = crate::i18n::strings().ops_account_mismatch;
    // SAFETY: the shell PID is queried for its token only. Both token
    // buffers stay live until the binary identity comparison completes.
    unsafe {
        let mut pid = 0;
        let hwnd = GetShellWindow();
        if hwnd.0.is_null() || GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0 || pid == 0 {
            return Err(blocked.into());
        }
        let shell =
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map_err(|_| blocked)?;
        let _shell = OwnedHandle::from_raw_handle(shell.0);
        let a = user(shell).map_err(|_| blocked)?;
        let b = user(GetCurrentProcess()).map_err(|_| blocked)?;
        EqualSid(
            (*a.as_ptr().cast::<TOKEN_USER>()).User.Sid,
            (*b.as_ptr().cast::<TOKEN_USER>()).User.Sid,
        )
        .map_err(|_| blocked.to_owned())
    }
}

/// Runs a modal message loop; the caller must release all window-state borrows first.
pub fn pick_folder_dialog(hwnd: HWND) -> Option<String> {
    // SAFETY: Standard STA COM FileOpenDialog with FOS_PICKFOLDERS; paired CoUninitialize on exit.
    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let need_uninit = hr.is_ok();
        let result = (|| -> Option<String> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let opts = dialog.GetOptions().ok()?;
            dialog
                .SetOptions(opts | FOS_PICKFOLDERS | FOS_PATHMUSTEXIST)
                .ok()?;
            dialog
                .SetTitle(crate::i18n::browse_dialog_title_wide())
                .ok()?;
            if dialog.Show(Some(hwnd)).is_err() {
                return None;
            }
            let item = dialog.GetResult().ok()?;
            let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let path = pwstr.to_string().ok();
            CoTaskMemFree(Some(pwstr.0.cast()));
            path
        })();
        if need_uninit {
            CoUninitialize();
        }
        result
    }
}

fn known_folder_path(folder_id: &GUID) -> Option<PathBuf> {
    // SAFETY: SHGetKnownFolderPath allocates a PWSTR freed via CoTaskMemFree.
    unsafe {
        let pwstr = SHGetKnownFolderPath(folder_id, KF_FLAG_DEFAULT, None).ok()?;
        let path = pwstr.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(pwstr.0.cast()));
        path
    }
}

fn create_shortcut(lnk_path: &Path, target_exe: &Path, description: &str) -> Result<(), String> {
    let s = crate::i18n::strings();
    if let Some(parent) = lnk_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}{e}", s.ops_shortcut_dir_failed))?;
    }
    // SAFETY: STA COM IShellLinkW + IPersistFile usage on valid NUL-terminated UTF-16 strings.
    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let need_uninit = hr.is_ok();
        let res = (|| -> Result<(), String> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("{}{e}", s.ops_shortcut_com_failed))?;
            let wtarget = to_wide(&target_exe.to_string_lossy());
            let wdir = to_wide(
                &target_exe
                    .parent()
                    .unwrap_or_else(|| Path::new(""))
                    .to_string_lossy(),
            );
            let wdesc = to_wide(description);
            link.SetPath(PCWSTR(wtarget.as_ptr()))
                .map_err(|e| format!("{}{e}", s.ops_shortcut_path_failed))?;
            link.SetWorkingDirectory(PCWSTR(wdir.as_ptr()))
                .map_err(|e| format!("{}{e}", s.ops_shortcut_workdir_failed))?;
            link.SetDescription(PCWSTR(wdesc.as_ptr()))
                .map_err(|e| format!("{}{e}", s.ops_shortcut_desc_failed))?;
            link.SetIconLocation(PCWSTR(wtarget.as_ptr()), 0)
                .map_err(|e| format!("{}{e}", s.ops_shortcut_icon_failed))?;
            let persist: IPersistFile = link
                .cast()
                .map_err(|e| format!("{}{e}", s.ops_shortcut_persist_failed))?;
            let wlnk = to_wide(&lnk_path.to_string_lossy());
            persist.Save(PCWSTR(wlnk.as_ptr()), true).map_err(|e| {
                format!(
                    "{}{}{}{e}",
                    s.ops_shortcut_save_prefix,
                    lnk_path.display(),
                    s.ops_shortcut_save_mid
                )
            })?;
            Ok(())
        })();
        if need_uninit {
            CoUninitialize();
        }
        res
    }
}

fn process_created(handle: HANDLE) -> Option<i64> {
    let mut created = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: handle has query rights; all time outputs are writable.
    unsafe { GetProcessTimes(handle, &mut created, &mut exit, &mut kernel, &mut user) }.ok()?;
    Some(((created.dwHighDateTime as i64) << 32) | created.dwLowDateTime as i64)
}

fn find_velt_pids_in_dir(install_dir: &str) -> Result<Vec<(u32, i64)>, String> {
    let target_exe = PathBuf::from(normalize_install_dir(install_dir)).join("velt.exe");
    let target_lower = target_exe.to_string_lossy().to_ascii_lowercase();
    let current_pid = std::process::id();
    let mut pids = Vec::new();

    // SAFETY: Toolhelp process snapshot enumerated cleanly and closed before return.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return Err(crate::i18n::strings().ops_cannot_confirm_exit.into());
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                if entry.th32ProcessID != 0
                    && entry.th32ProcessID != current_pid
                    && let Ok(proc_handle) = OpenProcess(
                        PROCESS_QUERY_LIMITED_INFORMATION,
                        false,
                        entry.th32ProcessID,
                    )
                {
                    let mut buf = [0u16; MAX_PATH as usize * 2];
                    let mut len = buf.len() as u32;
                    if QueryFullProcessImageNameW(
                        proc_handle,
                        PROCESS_NAME_FORMAT(0),
                        PWSTR(buf.as_mut_ptr()),
                        &mut len,
                    )
                    .is_ok()
                    {
                        let path = String::from_utf16_lossy(&buf[..len as usize]);
                        if path.to_ascii_lowercase() == target_lower
                            && let Some(created) = process_created(proc_handle)
                        {
                            pids.push((entry.th32ProcessID, created));
                        }
                    }
                    let _ = CloseHandle(proc_handle);
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    Ok(pids)
}

fn require_quiet(install_dir: &str) -> Result<(), String> {
    let active = find_velt_pids_in_dir(install_dir)?;
    maintenance::check_quiet(!active.is_empty())?;
    let image = Path::new(install_dir).join("velt.exe");
    if image.try_exists().map_err(|e| e.to_string())? {
        use std::os::windows::fs::OpenOptionsExt;
        file_ops::reject_reparse_path(&image).map_err(|e| e.to_string())?;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&image)
            .map_err(|e| format!("{}{e}", crate::i18n::strings().ops_exe_in_use_prefix))?;
    }
    Ok(())
}

fn write_uninstall_registry(entry: &UninstallEntry) -> Result<(), String> {
    let key = create_reg_key(HKEY_LOCAL_MACHINE, UNINSTALL_REG_SUBKEY)?;
    // Complete the ownership tuple before the display-only details so a
    // retry can still identify this installation if a later field fails.
    set_reg_sz(&key, "DisplayName", &entry.display_name)?;
    set_reg_sz(&key, "Publisher", &entry.publisher)?;
    set_reg_sz(&key, "InstallLocation", &entry.install_location)?;
    set_reg_sz(&key, "UninstallString", &entry.uninstall_string)?;
    set_reg_sz(&key, "DisplayVersion", &entry.display_version)?;
    set_reg_sz(&key, "DisplayIcon", &entry.display_icon)?;
    set_reg_dword(&key, "EstimatedSize", entry.estimated_size_kb)?;
    set_reg_dword(&key, "NoModify", 1)?;
    set_reg_dword(&key, "NoRepair", 1)?;
    Ok(())
}

fn startup_value_matches(value: &str, exe_path: &Path) -> bool {
    let quoted = format_quoted_command(exe_path);
    [
        quoted.as_str(),
        &format!("{quoted} --minimized"),
        &format!("{quoted} --no-elevate"),
        &format!("{quoted} --no-elevate --minimized"),
    ]
    .iter()
    .any(|expected| value.trim().eq_ignore_ascii_case(expected))
        || value
            .trim()
            .eq_ignore_ascii_case(&exe_path.to_string_lossy())
}

fn remove_owned_autostart(exe_path: &Path, name: &str) -> Result<(), String> {
    let Some(key) = open_reg_key(
        HKEY_CURRENT_USER,
        RUN_REG_SUBKEY,
        (KEY_QUERY_VALUE | KEY_SET_VALUE).0,
    )?
    else {
        return Ok(());
    };
    if query_reg_sz_from_key(&key, name)?
        .is_some_and(|value| startup_value_matches(&value, exe_path))
    {
        let name = to_wide(name);
        // SAFETY: The queried key has set-value access; the name buffer is terminated and live.
        unsafe { RegDeleteValueW(key.0, PCWSTR(name.as_ptr())) }
            .ok()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn set_autostart(enable: bool, exe_path: &Path) -> Result<(), String> {
    use crate::autostart_task::TaskStatus;
    let status = crate::autostart_task::repair_security(exe_path).map_err(|e| e.to_string())?;
    let s = crate::i18n::strings();
    if enable
        && matches!(
            status,
            TaskStatus::Foreign | TaskStatus::InvalidConfiguration
        )
    {
        return Err(s.ops_elevated_autostart_conflict.into());
    }
    if enable && status != TaskStatus::Enabled {
        let key = create_reg_key(HKEY_CURRENT_USER, RUN_REG_SUBKEY)?;
        if query_reg_sz_from_key(&key, APP_NAME)?
            .is_some_and(|value| !startup_value_matches(&value, exe_path))
        {
            return Err(s.ops_other_autostart_active.into());
        }
        let cmd = format!(
            "{} --no-elevate --minimized",
            format_quoted_command(exe_path)
        );
        set_reg_sz(&key, APP_NAME, &cmd)?;
    } else {
        remove_owned_autostart(exe_path, APP_NAME)?;
    }
    remove_owned_autostart(exe_path, "Pulse")
}

fn should_sync_ifeo_on_install(
    replace_taskmgr: bool,
    existing_debugger: Option<&str>,
    install_dir: &str,
) -> bool {
    if replace_taskmgr {
        return true;
    }
    existing_debugger.is_some_and(|dbg| is_velt_ifeo_debugger(dbg, install_dir))
}

fn should_recover_ifeo_on_install_failure(
    existing_debugger: Option<&str>,
    install_dir: &str,
    target_exe_exists: bool,
) -> bool {
    !target_exe_exists
        && existing_debugger.is_some_and(|dbg| is_velt_ifeo_debugger(dbg, install_dir))
}

fn should_cleanup_ifeo_on_uninstall(existing_debugger: Option<&str>, install_dir: &str) -> bool {
    existing_debugger.is_some_and(|dbg| is_velt_ifeo_debugger(dbg, install_dir))
}

fn set_ifeo(enable: bool, exe_path: &Path) -> Result<(), String> {
    let s = crate::i18n::strings();
    let access = (KEY_QUERY_VALUE | KEY_SET_VALUE | KEY_WOW64_64KEY).0;
    if enable {
        let key = create_reg_key_with_access(HKEY_LOCAL_MACHINE, TASKMGR_IFEO_SUBKEY, access)?;
        let Some(dir) = exe_path.parent() else {
            return Err(s.ops_missing_install_dir.into());
        };
        if query_reg_sz_from_key(&key, "Debugger")?
            .is_some_and(|value| !is_velt_ifeo_debugger(&value, &dir.to_string_lossy()))
        {
            return Err(s.ops_ifeo_other_owner.into());
        }
        set_reg_sz(&key, "Debugger", &format_ifeo_debugger_command(exe_path))
    } else {
        let Some(key) = open_reg_key(HKEY_LOCAL_MACHINE, TASKMGR_IFEO_SUBKEY, access)? else {
            return Ok(());
        };
        let Some(dir) = exe_path.parent() else {
            return Err(s.ops_missing_install_dir.into());
        };
        if !query_reg_sz_from_key(&key, "Debugger")?
            .is_some_and(|value| is_velt_ifeo_debugger(&value, &dir.to_string_lossy()))
        {
            return Ok(());
        }
        // SAFETY: The same queried key has set-value access; the static value name is terminated.
        unsafe { RegDeleteValueW(key.0, w!("Debugger")) }
            .ok()
            .map_err(|e| e.to_string())
    }
}

/// Load, but never resolve or execute, an existing shell link.
fn owns_shortcut(path: &Path, exe: &Path) -> Result<bool, String> {
    use windows::Win32::System::Com::STGM_READ;
    use windows::Win32::UI::Shell::SLGP_RAWPATH;
    file_ops::reject_reparse_path(path).map_err(|e| e.to_string())?;
    let wide = to_wide(&path.to_string_lossy());
    // SAFETY: the calling worker owns the apartment for the lifetime of the
    // two COM interfaces. No path lookup or link execution is requested.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|e| e.to_string())?;
        let check = (|| -> windows_core::Result<bool> {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            let persist: IPersistFile = link.cast()?;
            persist.Load(PCWSTR(wide.as_ptr()), STGM_READ)?;
            let mut target = vec![0u16; 32768];
            link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
            let len = target.iter().position(|v| *v == 0).unwrap_or(target.len());
            Ok(String::from_utf16(&target[..len])
                .is_ok_and(|raw| raw.eq_ignore_ascii_case(&exe.to_string_lossy())))
        })();
        CoUninitialize();
        check.map_err(|e| {
            let s = crate::i18n::strings();
            format!(
                "{}{}{}{e}",
                s.ops_shortcut_verify_prefix,
                path.display(),
                s.ops_shortcut_verify_sep
            )
        })
    }
}

fn install_link(folder: &GUID, exe: &Path) -> Result<(), String> {
    let s = crate::i18n::strings();
    let path = known_folder_path(folder)
        .ok_or(s.ops_shortcut_user_dir_missing)?
        .join("Velt.lnk");
    if path.try_exists().map_err(|e| e.to_string())? {
        if owns_shortcut(&path, exe)? {
            return Ok(());
        }
        return Err(format!(
            "{}{}",
            s.ops_shortcut_other_kept_prefix,
            path.display()
        ));
    }
    create_shortcut(&path, exe, s.ops_shortcut_desc_text)
}

fn remove_shortcuts(exe: &Path) -> Result<(), String> {
    let s = crate::i18n::strings();
    // The installer only creates links for this user. Never remove public links.
    for folder in [&FOLDERID_Desktop, &FOLDERID_Programs] {
        let dir = known_folder_path(folder).ok_or(s.ops_shortcut_verify_dir_missing)?;
        for name in ["Velt.lnk", "Pulse.lnk"] {
            let link = dir.join(name);
            if link.try_exists().map_err(|e| e.to_string())? && owns_shortcut(&link, exe)? {
                fs::remove_file(&link).map_err(|e| {
                    format!(
                        "{}{}{}{e}",
                        s.ops_shortcut_clean_prefix,
                        link.display(),
                        s.ops_shortcut_clean_mid
                    )
                })?;
            }
        }
    }
    Ok(())
}

fn preflight_dir(path: &Path) -> Result<(), String> {
    let s = crate::i18n::strings();
    let mut dir = path;
    while !dir.try_exists().map_err(|e| e.to_string())? {
        dir = dir.parent().ok_or(s.ops_dir_unavailable)?;
    }
    file_ops::reject_reparse_path(dir).map_err(|e| e.to_string())?;
    if !dir.is_dir() {
        return Err(s.ops_dir_invalid.into());
    }
    Ok(())
}

pub fn run_install<F>(opts: &InstallOptions, mut on_progress: F) -> Result<(), String>
where
    F: FnMut(f32, &str),
{
    validate_install_dir(&opts.install_dir)?;
    let raw_bytes = payload::decompress_velt_exe()?;
    let install_dir = normalize_install_dir(&opts.install_dir);
    let dir = Path::new(&install_dir);
    preflight_dir(dir)?;
    let exe = dir.join("velt.exe");
    let uninstaller = dir.join("uninstall.exe");
    let overlay = registered_installation()?;
    let files_present = exe.try_exists().map_err(|e| e.to_string())?
        || uninstaller.try_exists().map_err(|e| e.to_string())?;
    let pending = retry::pending(dir)?;
    // An unregistered pair may *only* resume the same verified publication.
    // install_pair checks a sealed intent, directory identity and each live
    // byte against this installer before publishing anything.
    maintenance::authorize_location(
        &install_dir,
        overlay.as_deref(),
        false,
        files_present && !pending,
    )?;
    confirm_account()?;
    require_quiet(&install_dir)?;
    let s = crate::i18n::strings();
    let current = std::env::current_exe().map_err(|e| e.to_string())?;
    if current
        .to_string_lossy()
        .eq_ignore_ascii_case(&uninstaller.to_string_lossy())
    {
        return Err(s.ops_use_standalone_installer.into());
    }
    let setup_bytes =
        fs::read(current).map_err(|e| format!("{}{e}", s.ops_read_installer_failed_prefix))?;
    let existing = query_reg_sz(HKEY_LOCAL_MACHINE, TASKMGR_IFEO_SUBKEY, "Debugger")?;
    on_progress(0.15, s.ops_prog_prepare_dir);
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    file_ops::reject_reparse_path(dir).map_err(|e| e.to_string())?;
    let entry = build_uninstall_entry(&install_dir, (raw_bytes.len() + setup_bytes.len()) as u64);
    on_progress(0.35, s.ops_prog_save_binaries);
    let registration = || {
        use maintenance::PublicationError::{NotStarted, Uncertain};
        if registered_installation().map_err(NotStarted)? != overlay {
            return Err(NotStarted(s.ops_reg_changed_not_started.into()));
        }
        if let Err(error) = write_uninstall_registry(&entry) {
            // Do not delete an unverified key after a partially completed
            // multi-field write. No registered data is restored from disk.
            if overlay.is_none() && matches!(registered_installation(), Ok(None)) {
                return Err(NotStarted(error));
            }
            return Err(Uncertain(error));
        }
        if registered_installation().map_err(Uncertain)?.as_deref() != Some(install_dir.as_str()) {
            return Err(Uncertain(s.ops_reg_location_mismatch.into()));
        }
        Ok(())
    };
    if let Err(error) = maintenance::install_pair(
        &exe,
        &uninstaller,
        &raw_bytes,
        &setup_bytes,
        overlay.is_some(),
        registration,
    ) {
        if !pending
            && !retry::pending(dir)?
            && should_recover_ifeo_on_install_failure(
                existing.as_deref(),
                &install_dir,
                exe.try_exists().map_err(|e| e.to_string())?,
            )
        {
            maintenance::clear_owned_binding(
                &install_dir,
                || query_reg_sz(HKEY_LOCAL_MACHINE, TASKMGR_IFEO_SUBKEY, "Debugger"),
                || set_ifeo(false, &exe),
            )
            .map_err(|e| format!("{error}{}{e}", s.ops_restore_settings_failed_mid))?;
        }
        return Err(error);
    }
    on_progress(0.75, s.ops_prog_apply_options);
    let mut errors = Vec::new();
    let mut apply = |label: &str, result: Result<(), String>| {
        if let Err(e) = result {
            errors.push(format!("{label}{}{e}", s.maint_save_failed_sep));
        }
    };
    if opts.desktop_shortcut {
        apply(
            s.ops_opt_desktop_shortcut,
            install_link(&FOLDERID_Desktop, &exe),
        );
    }
    if opts.start_menu_shortcut {
        apply(s.ops_opt_start_menu, install_link(&FOLDERID_Programs, &exe));
    }
    // Unchecked on upgrade means preserve either startup mechanism, not disable.
    if opts.autostart {
        apply(s.ops_opt_autostart, set_autostart(true, &exe));
    }
    if should_sync_ifeo_on_install(opts.replace_taskmgr, existing.as_deref(), &install_dir) {
        apply(s.ops_opt_taskmgr, set_ifeo(true, &exe));
    }
    if !errors.is_empty() {
        return Err(format!(
            "{}{}",
            s.ops_installed_partial_prefix,
            errors.join(s.maint_error_joiner)
        ));
    }
    on_progress(1.0, s.ops_prog_install_done);
    Ok(())
}

pub fn run_uninstall<F>(opts: &UninstallOptions, mut on_progress: F) -> Result<(), String>
where
    F: FnMut(f32, &str),
{
    let s = crate::i18n::strings();
    validate_install_dir(&opts.install_dir)?;
    let install_dir = normalize_install_dir(&opts.install_dir);
    let dir = Path::new(&install_dir);
    file_ops::reject_reparse_path(dir).map_err(|e| e.to_string())?;
    if !dir.is_dir() {
        return Err(s.ops_uninstall_dir_invalid.into());
    }
    let exe = dir.join("velt.exe");
    let helper = dir.join("uninstall.exe");
    let current = std::env::current_exe().map_err(|e| e.to_string())?;
    let self_uninstall = current
        .to_string_lossy()
        .eq_ignore_ascii_case(&helper.to_string_lossy());
    if current
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("uninstall.exe"))
        && !self_uninstall
    {
        return Err(s.ops_uninstaller_dir_mismatch.into());
    }
    let check_registration = || {
        maintenance::authorize_location(
            &install_dir,
            registered_installation()?.as_deref(),
            true,
            true,
        )
    };
    check_registration()?;
    if helper.try_exists().map_err(|e| e.to_string())? {
        file_ops::reject_reparse_path(&helper)
            .map_err(|e| format!("{}{e}", s.ops_verify_uninstaller_failed_prefix))?;
    }
    confirm_account()?;
    require_quiet(&install_dir)?;
    let data = if opts.delete_user_data {
        Some(
            known_folder_path(&windows::Win32::UI::Shell::FOLDERID_RoamingAppData)
                .ok_or(s.ops_appdata_unavailable)?,
        )
    } else {
        None
    };

    let removal = maintenance::begin_removal(&exe, &helper)?;
    on_progress(0.15, s.ops_prog_verify_bindings);
    let read = || query_reg_sz(HKEY_LOCAL_MACHINE, TASKMGR_IFEO_SUBKEY, "Debugger");
    maintenance::clear_owned_binding(&install_dir, read, || set_ifeo(false, &exe))?;
    on_progress(0.35, s.ops_prog_remove_user_items);
    crate::autostart_task::remove(&exe)
        .map_err(|e| format!("{}{e}", s.ops_verify_autostart_failed_prefix))?;
    remove_owned_autostart(&exe, APP_NAME)?;
    remove_owned_autostart(&exe, "Pulse")?;
    remove_shortcuts(&exe)?;
    if let Some(data) = data {
        maintenance::clean_data(&data)?;
    }

    on_progress(0.75, s.ops_prog_remove_files);
    maintenance::remove_pair(
        removal,
        &exe,
        &helper,
        || {
            check_registration()?;
            require_quiet(&install_dir)?;
            if should_cleanup_ifeo_on_uninstall(read()?.as_deref(), &install_dir) {
                return Err(s.ops_binding_changed_kept.into());
            }
            Ok(())
        },
        || {
            if self_uninstall {
                schedule_self_delete(&install_dir)
            } else {
                file_ops::reject_reparse_path(&helper).map_err(|e| e.to_string())?;
                fs::remove_file(&helper).map_err(|e| {
                    format!(
                        "{}{}{}{e}",
                        s.ops_helper_remains_prefix,
                        helper.display(),
                        s.ops_helper_remains_sep
                    )
                })
            }
        },
        || delete_reg_key(HKEY_LOCAL_MACHINE, UNINSTALL_REG_SUBKEY),
    )?;
    on_progress(1.0, s.ops_prog_uninstall_done);
    Ok(())
}

fn schedule_self_delete(install_dir: &str) -> Result<(), String> {
    let s = crate::i18n::strings();
    let current = std::env::current_exe().map_err(|e| e.to_string())?;
    validate_install_dir(install_dir)?;
    if !current.to_string_lossy().eq_ignore_ascii_case(
        &Path::new(install_dir)
            .join("uninstall.exe")
            .to_string_lossy(),
    ) {
        return Err(s.ops_helper_path_mismatch.into());
    }
    file_ops::reject_reparse_path(&current).map_err(|e| e.to_string())?;
    let wide = to_wide(&current.to_string_lossy());
    // SAFETY: only this running, checked helper file is scheduled. Never
    // schedule deletion of the containing directory or any unknown files.
    unsafe {
        windows::Win32::Storage::FileSystem::MoveFileExW(
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            windows::Win32::Storage::FileSystem::MOVEFILE_DELAY_UNTIL_REBOOT,
        )
    }
    .map_err(|e| format!("{}{e}", s.ops_schedule_cleanup_failed_prefix))
}

pub fn launch_velt(install_dir: &str) -> Result<(), String> {
    let s = crate::i18n::strings();
    let exe = PathBuf::from(normalize_install_dir(install_dir)).join("velt.exe");
    if !exe.is_file() {
        return Err(s.ops_launch_missing_exe.into());
    }
    let wexe = to_wide(&exe.to_string_lossy());
    let wdir = to_wide(&normalize_install_dir(install_dir));
    // SAFETY: Launches installed velt.exe via ShellExecuteW.
    unsafe {
        let status = ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wexe.as_ptr()),
            w!("--from-installer"),
            PCWSTR(wdir.as_ptr()),
            SW_SHOWNORMAL,
        );
        if (status.0 as isize) <= 32 {
            return Err(format!(
                "{}{}{}",
                s.ops_launch_failed_prefix, status.0 as isize, s.ops_launch_failed_suffix
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        should_cleanup_ifeo_on_uninstall, should_recover_ifeo_on_install_failure,
        should_sync_ifeo_on_install,
    };

    #[test]
    fn malformed_registry_values_never_authorize_replacement() {
        use windows::Win32::System::Registry::{REG_DWORD, REG_EXPAND_SZ, REG_SZ};
        let value = super::reg_sz_bytes(r#""C:\Apps\Velt\velt.exe""#);
        assert!(super::decode_owned_reg_string(REG_SZ, &value).is_ok());
        assert!(super::decode_owned_reg_string(REG_EXPAND_SZ, &value).is_ok());
        assert!(super::decode_owned_reg_string(REG_DWORD, &value).is_err());
        assert!(super::decode_owned_reg_string(REG_SZ, &[0]).is_err());
        assert!(super::decode_owned_reg_string(REG_SZ, &[0, 0xd8, 0, 0]).is_err());
    }

    #[test]
    fn uninstall_rejects_unchecked_directories_before_any_side_effect() {
        let missing = std::env::temp_dir().join(format!(
            "velt-missing-{}",
            super::file_ops::random_name().unwrap()
        ));
        let mut progress_called = false;
        let result = super::run_uninstall(
            &super::UninstallOptions {
                install_dir: missing.to_string_lossy().into_owned(),
                delete_user_data: true,
            },
            |_, _| progress_called = true,
        );
        assert!(result.is_err());
        assert!(!progress_called);
        assert!(!missing.exists());
    }

    #[test]
    fn uninstall_rejects_a_file_as_the_install_directory() {
        let path = std::env::temp_dir().join(format!(
            "velt-not-a-directory-{}",
            super::file_ops::random_name().unwrap()
        ));
        super::fs::write(&path, b"keep").unwrap();
        let result = super::run_uninstall(
            &super::UninstallOptions {
                install_dir: path.to_string_lossy().into_owned(),
                delete_user_data: true,
            },
            |_, _| panic!("invalid directory must not reach uninstall operations"),
        );
        assert!(result.is_err());
        assert_eq!(super::fs::read(&path).unwrap(), b"keep");
        super::fs::remove_file(path).unwrap();
    }

    #[test]
    fn startup_cleanup_preserves_other_installations_and_extra_arguments() {
        let exe = std::path::Path::new(r"C:\Apps\Velt\velt.exe");
        assert!(super::startup_value_matches(
            r#""C:\Apps\Velt\velt.exe" --no-elevate"#,
            exe
        ));
        assert!(!super::startup_value_matches(r#""D:\Other\velt.exe""#, exe));
        assert!(!super::startup_value_matches(
            r#""C:\Apps\Velt\velt.exe" --other"#,
            exe
        ));
    }

    #[test]
    fn overwrite_install_syncs_ifeo_when_velt_debugger_is_active() {
        assert!(should_sync_ifeo_on_install(
            true,
            None,
            r"C:\Program Files\Velt"
        ));
        assert!(!should_sync_ifeo_on_install(
            false,
            Some(r#""D:\Old\Velt\velt.exe""#),
            r"C:\Program Files\Velt"
        ));
        assert!(should_sync_ifeo_on_install(
            false,
            Some(r"C:\Program Files\Velt\velt.exe"),
            r"C:\Program Files\Velt"
        ));
        assert!(!should_sync_ifeo_on_install(
            false,
            Some(r#""C:\Sysinternals\procexp64.exe""#),
            r"C:\Program Files\Velt"
        ));
        assert!(!should_sync_ifeo_on_install(
            false,
            None,
            r"C:\Program Files\Velt"
        ));
    }

    #[test]
    fn install_failure_recovers_ifeo_only_when_target_exe_missing_and_velt_active() {
        assert!(should_recover_ifeo_on_install_failure(
            Some(r#""C:\Program Files\Velt\velt.exe""#),
            r"C:\Program Files\Velt",
            false
        ));
        assert!(!should_recover_ifeo_on_install_failure(
            Some(r"D:\Portable\velt.exe"),
            r"C:\Program Files\Velt",
            false
        ));
        assert!(!should_recover_ifeo_on_install_failure(
            Some(r#""C:\Program Files\Velt\velt.exe""#),
            r"C:\Program Files\Velt",
            true
        ));
        assert!(!should_recover_ifeo_on_install_failure(
            Some(r#""C:\Sysinternals\procexp64.exe""#),
            r"C:\Program Files\Velt",
            false
        ));
        assert!(!should_recover_ifeo_on_install_failure(
            None,
            r"C:\Program Files\Velt",
            false
        ));
    }

    #[test]
    fn uninstall_cleans_up_velt_ifeo_debugger_only() {
        assert!(should_cleanup_ifeo_on_uninstall(
            Some(r#""C:\Program Files\Velt\velt.exe""#),
            r"C:\Program Files\Velt"
        ));
        assert!(!should_cleanup_ifeo_on_uninstall(
            Some(r"D:\Old\velt.exe"),
            r"C:\Program Files\Velt"
        ));
        assert!(!should_cleanup_ifeo_on_uninstall(
            Some(r#""C:\Sysinternals\procexp64.exe""#),
            r"C:\Program Files\Velt"
        ));
        assert!(!should_cleanup_ifeo_on_uninstall(
            None,
            r"C:\Program Files\Velt"
        ));
    }
}
