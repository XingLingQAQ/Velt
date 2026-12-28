//! Embedded `VeltService` — zero-driver `LocalSystem` Windows Service for Velt+.
//!
//! Migrated into `velt.exe` so the flagship edition no longer ships or depends
//! on a separate `velt-service.exe`. The same executable serves both roles:
//! - normal launch (no service flag) → desktop UI;
//! - `--service` → SCM service host for both Named Pipe endpoints.
//!
//! Hosts two local Named Pipe endpoints via [`velt_core::plus::PlusPipeServer`]:
//! - `\\.\pipe\VeltPlusServiceV1`: strict `LocalSystem` + `BUILTIN\Administrators` full-control RPC.
//! - `\\.\pipe\VeltPlusServiceReadOnlyV1`: read-only inspection RPC for local interactive users.

use std::ffi::c_void;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use velt_core::plus::{
    PLUS_PIPE_NAME, PLUS_READONLY_PIPE_NAME, PlusClient, PlusPipeServer, PlusRequest, PlusResponse,
    capture_service_build_fingerprint, current_executable_fingerprint, stop_etw_diag,
};
use windows::Win32::Foundation::{
    ERROR_FAILED_SERVICE_CONTROLLER_CONNECT, ERROR_INSUFFICIENT_BUFFER,
    ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_EXISTS, NO_ERROR,
};
use windows::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler};
use windows::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService,
    CreateServiceW, DeleteService, OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW,
    QueryServiceConfigW, QueryServiceStatus, RegisterServiceCtrlHandlerExW, SC_HANDLE,
    SC_MANAGER_ALL_ACCESS, SC_MANAGER_CONNECT, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP,
    SERVICE_AUTO_START, SERVICE_CHANGE_CONFIG, SERVICE_CONFIG_DESCRIPTION,
    SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP,
    SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL, SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS,
    SERVICE_RUNNING, SERVICE_START, SERVICE_START_PENDING, SERVICE_STATUS,
    SERVICE_STATUS_CURRENT_STATE, SERVICE_STATUS_HANDLE, SERVICE_STOP, SERVICE_STOP_PENDING,
    SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS, SetServiceStatus,
    StartServiceCtrlDispatcherW, StartServiceW,
};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR, w};

const STANDARD_RIGHT_DELETE: u32 = 0x0001_0000;
const STOP_WAIT_HINT_MS: u32 = 20_000;

const SERVICE_NAME_STR: &str = "VeltService";
const SERVICE_RUN_FLAG: &str = "--service";
const SERVICE_CONSOLE_FLAG: &str = "--service-console";
const SERVICE_INSTALL_FLAG: &str = "--service-install";
const SERVICE_UNINSTALL_FLAG: &str = "--service-uninstall";
const SERVICE_STATUS_FLAG: &str = "--service-status";
const SERVICE_HELP_FLAG: &str = "--service-help";
const SERVICE_DISPLAY_NAME_STR: &str = "Velt+ Privileged System Service";
const SERVICE_DESCRIPTION_STR: &str =
    "Zero-driver LocalSystem service providing privileged diagnostics and control for Velt+.";

#[derive(Debug, Clone, PartialEq, Eq)]
enum CliAction {
    RunAsService,
    Console,
    Install { start: bool },
    Uninstall,
    Status,
    Help,
}

fn parse_cli_args<I, S>(args: I) -> Result<CliAction, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let items: Vec<String> = args.into_iter().map(|s| s.as_ref().to_owned()).collect();
    let Some(first) = items.first() else {
        return Ok(CliAction::RunAsService);
    };

    match first.as_str() {
        SERVICE_RUN_FLAG => Ok(CliAction::RunAsService),
        SERVICE_CONSOLE_FLAG => Ok(CliAction::Console),
        SERVICE_INSTALL_FLAG => {
            let start = items.iter().skip(1).any(|a| a == "--start");
            Ok(CliAction::Install { start })
        }
        SERVICE_UNINSTALL_FLAG => Ok(CliAction::Uninstall),
        SERVICE_STATUS_FLAG => Ok(CliAction::Status),
        SERVICE_HELP_FLAG => Ok(CliAction::Help),
        other => Err(format!("Unknown service argument: {other}")),
    }
}

/// Intercepts embedded-service CLI flags before GUI startup.
/// Returns `None` for normal desktop launches.
pub(crate) fn dispatch_cli(args: &[std::ffi::OsString]) -> Option<ExitCode> {
    let first = args.first()?;
    let first = first.to_str()?;
    if !first.starts_with("--service") {
        return None;
    }
    let action = match parse_cli_args(args.iter().map(|a| a.to_string_lossy())) {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("{msg}");
            print_help();
            return Some(ExitCode::from(2));
        }
    };
    let res = match action {
        CliAction::RunAsService => run_as_service(),
        CliAction::Console => run_console(),
        CliAction::Install { start } => install_service(start),
        CliAction::Uninstall => uninstall_service(),
        CliAction::Status => query_status(),
        CliAction::Help => {
            print_help();
            Ok(())
        }
    };
    match res {
        Ok(()) => Some(ExitCode::SUCCESS),
        Err(err) => {
            eprintln!("Error: {err}");
            Some(ExitCode::FAILURE)
        }
    }
}

fn format_service_binary_path(exe_path: &Path) -> String {
    let raw = exe_path.to_string_lossy();
    let quoted = if raw.starts_with('"') && raw.ends_with('"') {
        raw.into_owned()
    } else {
        format!("\"{raw}\"")
    };
    format!("{quoted} {SERVICE_RUN_FLAG}")
}

fn print_help() {
    println!("velt.exe — embedded Velt+ LocalSystem service");
    println!("  Admin pipe:     {PLUS_PIPE_NAME}");
    println!("  Read-only pipe: {PLUS_READONLY_PIPE_NAME}");
    println!("Usage:");
    println!(
        "  velt.exe {SERVICE_RUN_FLAG}                      Run as Windows Service (invoked by SCM)"
    );
    println!(
        "  velt.exe {SERVICE_CONSOLE_FLAG}            Run Named Pipe servers in foreground console"
    );
    println!(
        "  velt.exe {SERVICE_INSTALL_FLAG} [--start]  Install/update VeltService (requires Admin)"
    );
    println!(
        "  velt.exe {SERVICE_UNINSTALL_FLAG}          Stop and remove VeltService (requires Admin)"
    );
    println!("  velt.exe {SERVICE_STATUS_FLAG}             Query VeltService SCM status");
}

struct OwnedScHandle(SC_HANDLE);
impl Drop for OwnedScHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Handle was returned by OpenSCManagerW, OpenServiceW, or CreateServiceW.
            let _ = unsafe { CloseServiceHandle(self.0) };
        }
    }
}

// --- Global runtime state for SCM / Console control callbacks ---

struct ServiceRuntime {
    status_handle: SERVICE_STATUS_HANDLE,
    servers: Vec<Arc<PlusPipeServer>>,
    stopping: Arc<AtomicBool>,
}

// SAFETY: SERVICE_STATUS_HANDLE is an opaque SCM token valid across threads for SetServiceStatus.
unsafe impl Send for ServiceRuntime {}

static SERVICE_RUNTIME: OnceLock<Mutex<ServiceRuntime>> = OnceLock::new();
static CONSOLE_SERVERS: OnceLock<Mutex<Vec<Arc<PlusPipeServer>>>> = OnceLock::new();

fn runtime_slot() -> &'static Mutex<ServiceRuntime> {
    SERVICE_RUNTIME.get_or_init(|| {
        Mutex::new(ServiceRuntime {
            status_handle: SERVICE_STATUS_HANDLE::default(),
            servers: Vec::new(),
            stopping: Arc::new(AtomicBool::new(false)),
        })
    })
}

fn console_slot() -> &'static Mutex<Vec<Arc<PlusPipeServer>>> {
    CONSOLE_SERVERS.get_or_init(|| Mutex::new(Vec::new()))
}

fn set_service_state(
    handle: SERVICE_STATUS_HANDLE,
    state: SERVICE_STATUS_CURRENT_STATE,
    controls_accepted: u32,
    exit_code: u32,
    checkpoint: u32,
    wait_hint_ms: u32,
) {
    if handle.is_invalid() {
        return;
    }
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: controls_accepted,
        dwWin32ExitCode: exit_code,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: checkpoint,
        dwWaitHint: wait_hint_ms,
    };
    // SAFETY: handle is a live SERVICE_STATUS_HANDLE from RegisterServiceCtrlHandlerExW.
    let _ = unsafe { SetServiceStatus(handle, &status) };
}

unsafe extern "system" fn service_ctrl_handler(
    control: u32,
    _event_type: u32,
    _event_data: *mut c_void,
    _context: *mut c_void,
) -> u32 {
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            let (handle, servers, stopping) = match runtime_slot().lock() {
                Ok(guard) => (
                    guard.status_handle,
                    guard.servers.clone(),
                    Arc::clone(&guard.stopping),
                ),
                Err(poisoned) => {
                    let guard = poisoned.into_inner();
                    (
                        guard.status_handle,
                        guard.servers.clone(),
                        Arc::clone(&guard.stopping),
                    )
                }
            };
            stopping.store(true, Ordering::Release);
            set_service_state(
                handle,
                SERVICE_STOP_PENDING,
                0,
                NO_ERROR.0,
                1,
                STOP_WAIT_HINT_MS,
            );
            for srv in servers {
                srv.signal_stop();
            }
            NO_ERROR.0
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR.0,
        _ => NO_ERROR.0,
    }
}

fn run_dual_servers(
    admin_srv: Arc<PlusPipeServer>,
    ro_srv: Arc<PlusPipeServer>,
) -> Result<(), velt_core::CoreError> {
    let admin_for_ro = Arc::clone(&admin_srv);
    let ro_for_ro = Arc::clone(&ro_srv);
    let ro_handle = thread::spawn(move || {
        let res = ro_for_ro.run();
        // Symmetric wakeup: if the read-only server exits first (e.g. accept error),
        // immediately wake the admin server's stop_event so it cannot hang.
        admin_for_ro.signal_stop();
        res
    });

    let admin_res = admin_srv.run();
    // Symmetric wakeup: ensure the read-only server stops when admin exits.
    ro_srv.signal_stop();

    let ro_res = match ro_handle.join() {
        Ok(r) => r,
        Err(_) => Err(velt_core::CoreError::Win32(1)),
    };

    // Always tear down any active on-demand kernel ETW session before exiting.
    stop_etw_diag();

    admin_res.and(ro_res)
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut PWSTR) {
    let service_name = HSTRING::from(SERVICE_NAME_STR);
    // SAFETY: Registering the static service control handler for VeltService.
    let status_handle = match unsafe {
        RegisterServiceCtrlHandlerExW(
            PCWSTR(service_name.as_ptr()),
            Some(service_ctrl_handler),
            None,
        )
    } {
        Ok(h) => h,
        Err(_) => return,
    };

    set_service_state(
        status_handle,
        SERVICE_START_PENDING,
        0,
        NO_ERROR.0,
        1,
        5_000,
    );

    let stop = Arc::new(AtomicBool::new(false));
    let admin_server = match PlusPipeServer::new(Arc::clone(&stop)) {
        Ok(s) => Arc::new(s),
        Err(velt_core::CoreError::Win32(code)) => {
            set_service_state(status_handle, SERVICE_STOPPED, 0, code, 0, 0);
            return;
        }
        Err(_) => {
            set_service_state(status_handle, SERVICE_STOPPED, 0, 1, 0, 0);
            return;
        }
    };
    let ro_server = match PlusPipeServer::new_read_only(Arc::clone(&stop)) {
        Ok(s) => Arc::new(s),
        Err(velt_core::CoreError::Win32(code)) => {
            set_service_state(status_handle, SERVICE_STOPPED, 0, code, 0, 0);
            return;
        }
        Err(_) => {
            set_service_state(status_handle, SERVICE_STOPPED, 0, 1, 0, 0);
            return;
        }
    };

    let stopping = Arc::new(AtomicBool::new(false));
    if let Ok(mut guard) = runtime_slot().lock() {
        guard.status_handle = status_handle;
        guard.servers = vec![Arc::clone(&admin_server), Arc::clone(&ro_server)];
        guard.stopping = Arc::clone(&stopping);
    }

    set_service_state(
        status_handle,
        SERVICE_RUNNING,
        SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN,
        NO_ERROR.0,
        0,
        0,
    );

    // Keep SCM informed with incrementing dwCheckPoint while worker threads drain on stop.
    let drain_done = Arc::new(AtomicBool::new(false));
    let drain_done_bg = Arc::clone(&drain_done);
    let stopping_bg = Arc::clone(&stopping);
    let handle_raw = status_handle.0 as usize;
    let ticker = thread::spawn(move || {
        let mut checkpoint = 2u32;
        while !drain_done_bg.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(500));
            if stopping_bg.load(Ordering::Acquire) && !drain_done_bg.load(Ordering::Acquire) {
                set_service_state(
                    SERVICE_STATUS_HANDLE(handle_raw as *mut c_void),
                    SERVICE_STOP_PENDING,
                    0,
                    NO_ERROR.0,
                    checkpoint,
                    STOP_WAIT_HINT_MS,
                );
                checkpoint = checkpoint.saturating_add(1);
            }
        }
    });

    let exit_code = match run_dual_servers(admin_server, ro_server) {
        Ok(()) => NO_ERROR.0,
        Err(velt_core::CoreError::Win32(code)) => code,
        Err(_) => 1,
    };

    drain_done.store(true, Ordering::Release);
    let _ = ticker.join();

    if let Ok(mut guard) = runtime_slot().lock() {
        guard.servers.clear();
    }

    set_service_state(status_handle, SERVICE_STOPPED, 0, exit_code, 0, 0);
}

fn run_as_service() -> Result<(), String> {
    // Capture the exact binary fingerprint at service start (before any app update can
    // replace the executable on disk) so non-elevated Velt+ instances can detect staleness.
    let _ = capture_service_build_fingerprint();
    let mut name_utf16: Vec<u16> = SERVICE_NAME_STR
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: PWSTR(name_utf16.as_mut_ptr()),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW {
            lpServiceName: PWSTR::null(),
            lpServiceProc: None,
        },
    ];

    // SAFETY: table is null-terminated and name_utf16 outlives StartServiceCtrlDispatcherW.
    match unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } {
        Ok(()) => Ok(()),
        Err(err) => {
            let code = err.code().0 as u32 & 0xffff;
            if code == ERROR_FAILED_SERVICE_CONTROLLER_CONNECT.0 {
                Err(
                    "velt.exe must be started with --service by Windows Service Control Manager, or run with --service-console."
                        .to_owned(),
                )
            } else {
                Err(format!(
                    "StartServiceCtrlDispatcherW failed (0x{:08X})",
                    err.code().0 as u32
                ))
            }
        }
    }
}

unsafe extern "system" fn console_ctrl_handler(ctrl_type: u32) -> BOOL {
    if ctrl_type == CTRL_C_EVENT || ctrl_type == CTRL_BREAK_EVENT {
        if let Ok(guard) = console_slot().lock() {
            for srv in guard.iter() {
                srv.signal_stop();
            }
        }
        return BOOL(1);
    }
    BOOL(0)
}

fn run_console() -> Result<(), String> {
    let _ = capture_service_build_fingerprint();
    let stop = Arc::new(AtomicBool::new(false));
    let admin_server = Arc::new(
        PlusPipeServer::new(Arc::clone(&stop))
            .map_err(|e| format!("Failed to initialize admin pipe server: {e}"))?,
    );
    let ro_server = Arc::new(
        PlusPipeServer::new_read_only(Arc::clone(&stop))
            .map_err(|e| format!("Failed to initialize read-only pipe server: {e}"))?,
    );

    if let Ok(mut guard) = console_slot().lock() {
        *guard = vec![Arc::clone(&admin_server), Arc::clone(&ro_server)];
    }

    // SAFETY: Installing a process-wide Ctrl+C/Break handler that signals both servers to stop.
    let _ = unsafe { SetConsoleCtrlHandler(Some(console_ctrl_handler), true) };

    println!("VeltService console mode listening on:");
    println!("  Admin pipe:     {PLUS_PIPE_NAME}");
    println!("  Read-only pipe: {PLUS_READONLY_PIPE_NAME}");
    println!("Press Ctrl+C to stop...");

    let res =
        run_dual_servers(admin_server, ro_server).map_err(|e| format!("Pipe server failed: {e}"));

    if let Ok(mut guard) = console_slot().lock() {
        guard.clear();
    }
    res
}

fn install_service(start: bool) -> Result<(), String> {
    let exe_path = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
    let bin_path = HSTRING::from(format_service_binary_path(&exe_path));
    let name = HSTRING::from(SERVICE_NAME_STR);
    let display = HSTRING::from(SERVICE_DISPLAY_NAME_STR);

    // SAFETY: Opening local Service Control Manager with full access to create/update VeltService.
    let scm = OwnedScHandle(
        unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS) }
            .map_err(|e| format!("OpenSCManagerW failed (Administrator required): {e}"))?,
    );

    // SAFETY: Creating a LocalSystem Win32 own-process auto-start service.
    let service = match unsafe {
        CreateServiceW(
            scm.0,
            PCWSTR(name.as_ptr()),
            PCWSTR(display.as_ptr()),
            SERVICE_START
                | SERVICE_STOP
                | SERVICE_QUERY_STATUS
                | STANDARD_RIGHT_DELETE
                | SERVICE_CHANGE_CONFIG,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_AUTO_START,
            SERVICE_ERROR_NORMAL,
            PCWSTR(bin_path.as_ptr()),
            PCWSTR::null(),
            None,
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
        )
    } {
        Ok(h) => OwnedScHandle(h),
        Err(err) if (err.code().0 as u32 & 0xffff) == ERROR_SERVICE_EXISTS.0 => {
            // SAFETY: Service already exists; open it, stop any old standalone
            // `velt-service.exe` instance, and update the binary path in place.
            let existing = OwnedScHandle(
                unsafe {
                    OpenServiceW(
                        scm.0,
                        PCWSTR(name.as_ptr()),
                        SERVICE_START | SERVICE_STOP | SERVICE_QUERY_STATUS | SERVICE_CHANGE_CONFIG,
                    )
                }
                .map_err(|e| format!("OpenServiceW failed: {e}"))?,
            );
            let mut status = SERVICE_STATUS::default();
            // SAFETY: Querying current state before migrating the service binary path.
            unsafe { QueryServiceStatus(existing.0, &mut status) }
                .map_err(|e| format!("QueryServiceStatus failed: {e}"))?;
            if status.dwCurrentState != SERVICE_STOPPED {
                if status.dwCurrentState != SERVICE_STOP_PENDING {
                    // SAFETY: Stopping the old service executable before updating its path.
                    unsafe { ControlService(existing.0, SERVICE_CONTROL_STOP, &mut status) }
                        .map_err(|e| format!("ControlService(STOP) failed: {e}"))?;
                }
                let deadline = Instant::now() + Duration::from_secs(20);
                while status.dwCurrentState != SERVICE_STOPPED {
                    if Instant::now() >= deadline {
                        return Err(format!(
                            "{SERVICE_NAME_STR} did not stop within 20s while updating to velt.exe"
                        ));
                    }
                    thread::sleep(Duration::from_millis(100));
                    // SAFETY: Polling until the old service instance releases its executable.
                    unsafe { QueryServiceStatus(existing.0, &mut status) }
                        .map_err(|e| format!("QueryServiceStatus failed while stopping: {e}"))?;
                }
            }
            // SAFETY: Updating existing service registration to point at the
            // embedded mode of the running velt.exe and LocalSystem auto-start.
            unsafe {
                ChangeServiceConfigW(
                    existing.0,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    PCWSTR(bin_path.as_ptr()),
                    PCWSTR::null(),
                    None,
                    PCWSTR::null(),
                    w!("LocalSystem"),
                    PCWSTR::null(),
                    PCWSTR(display.as_ptr()),
                )
            }
            .map_err(|e| format!("ChangeServiceConfigW failed: {e}"))?;
            existing
        }
        Err(err) => return Err(format!("CreateServiceW failed: {err}")),
    };

    let mut desc_utf16: Vec<u16> = SERVICE_DESCRIPTION_STR
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let desc = SERVICE_DESCRIPTIONW {
        lpDescription: PWSTR(desc_utf16.as_mut_ptr()),
    };
    // SAFETY: desc points to a valid NUL-terminated UTF-16 string for the duration of the call.
    unsafe {
        ChangeServiceConfig2W(
            service.0,
            SERVICE_CONFIG_DESCRIPTION,
            Some((&desc as *const SERVICE_DESCRIPTIONW).cast::<c_void>()),
        )
    }
    .map_err(|e| format!("ChangeServiceConfig2W failed: {e}"))?;

    println!("Installed {SERVICE_NAME_STR} -> {}", exe_path.display());

    if start {
        // SAFETY: Starting the newly installed/updated VeltService.
        match unsafe { StartServiceW(service.0, None) } {
            Ok(()) => println!("Started {SERVICE_NAME_STR}."),
            Err(err) if (err.code().0 as u32 & 0xffff) == ERROR_SERVICE_ALREADY_RUNNING.0 => {
                println!("{SERVICE_NAME_STR} is already running.");
            }
            Err(err) => return Err(format!("StartServiceW failed: {err}")),
        }
    }

    Ok(())
}

/// Result of checking whether the installed `VeltService` matches the running `velt.exe`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ServiceUpdateStatus {
    NotInstalled,
    UpToDate,
    Stale {
        /// Whether the service should be started again after re-registering it.
        start_service: bool,
    },
    /// SCM / pipe state could not be read reliably; do not prompt the user.
    Unknown,
}

struct ServiceRegistration {
    binary_path: String,
    start_type: windows::Win32::System::Services::SERVICE_START_TYPE,
    state: SERVICE_STATUS_CURRENT_STATE,
}

enum RegistrationQuery {
    Missing,
    Found(ServiceRegistration),
    Unavailable,
}

fn query_service_registration() -> RegistrationQuery {
    let name = HSTRING::from(SERVICE_NAME_STR);
    // SAFETY: Opening local SCM with connect rights (available to standard users).
    let scm = match unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) } {
        Ok(h) => OwnedScHandle(h),
        Err(_) => return RegistrationQuery::Unavailable,
    };
    // SAFETY: Opening VeltService with read-only config/status rights.
    let service = match unsafe {
        OpenServiceW(
            scm.0,
            PCWSTR(name.as_ptr()),
            SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG,
        )
    } {
        Ok(h) => OwnedScHandle(h),
        Err(err) if (err.code().0 as u32 & 0xffff) == ERROR_SERVICE_DOES_NOT_EXIST.0 => {
            return RegistrationQuery::Missing;
        }
        Err(_) => return RegistrationQuery::Unavailable,
    };

    let mut status = SERVICE_STATUS::default();
    // SAFETY: Querying current service state into stack-allocated SERVICE_STATUS.
    if unsafe { QueryServiceStatus(service.0, &mut status) }.is_err() {
        return RegistrationQuery::Unavailable;
    }

    let mut needed = 0u32;
    // SAFETY: First call obtains the required buffer size for QueryServiceConfigW.
    let first = unsafe { QueryServiceConfigW(service.0, None, 0, &mut needed) };
    if let Err(err) = first {
        let code = err.code().0 as u32 & 0xffff;
        if code != ERROR_INSUFFICIENT_BUFFER.0 || needed == 0 {
            return RegistrationQuery::Unavailable;
        }
    }
    if needed == 0 {
        return RegistrationQuery::Unavailable;
    }
    let words = (needed as usize).div_ceil(size_of::<u64>());
    let mut buf = vec![0u64; words.max(1)];
    let mut written = 0u32;
    // SAFETY: `buf` is 8-byte aligned and at least `needed` bytes for QUERY_SERVICE_CONFIGW.
    if unsafe {
        QueryServiceConfigW(
            service.0,
            Some(buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>()),
            (buf.len() * size_of::<u64>()) as u32,
            &mut written,
        )
    }
    .is_err()
    {
        return RegistrationQuery::Unavailable;
    }
    // SAFETY: QueryServiceConfigW succeeded and populated a QUERY_SERVICE_CONFIGW header.
    let cfg = unsafe { &*(buf.as_ptr().cast::<QUERY_SERVICE_CONFIGW>()) };
    // SAFETY: lpBinaryPathName is a valid NUL-terminated string owned by `buf`.
    let binary_path = unsafe { cfg.lpBinaryPathName.to_string() }.unwrap_or_default();
    if binary_path.is_empty() {
        return RegistrationQuery::Unavailable;
    }
    RegistrationQuery::Found(ServiceRegistration {
        binary_path,
        start_type: cfg.dwStartType,
        state: status.dwCurrentState,
    })
}

fn parse_service_binary_exe(binary_path: &str) -> PathBuf {
    let trimmed = binary_path.trim();
    if let Some(rest) = trimmed.strip_prefix('"')
        && let Some(end) = rest.find('"')
    {
        return PathBuf::from(&rest[..end]);
    }
    if let Some(stripped) = trimmed
        .strip_suffix(" --service")
        .or_else(|| trimmed.strip_suffix("--service"))
    {
        return PathBuf::from(stripped.trim());
    }
    PathBuf::from(trimmed)
}

fn same_executable_path(a: &Path, b: &Path) -> bool {
    let normalized = |p: &Path| {
        let raw = p
            .to_string_lossy()
            .trim()
            .trim_matches('"')
            .replace('/', "\\");
        let without_verbatim = raw.strip_prefix(r"\\?\").unwrap_or(raw.as_str());
        without_verbatim.trim_end_matches('\\').to_ascii_lowercase()
    };
    normalized(a) == normalized(b)
}

enum ServiceBuildProbe {
    Fingerprint(u64),
    /// Service is reachable but the request was rejected at protocol level (old build).
    Unsupported,
    Unavailable,
}

fn probe_running_service_fingerprint() -> ServiceBuildProbe {
    let client = PlusClient::read_only();
    for attempt in 0..10 {
        match client.request(&PlusRequest::QueryServiceBuild) {
            Ok(PlusResponse::ServiceBuild { fingerprint }) => {
                return ServiceBuildProbe::Fingerprint(fingerprint);
            }
            Ok(_) => return ServiceBuildProbe::Unsupported,
            Err(_) if attempt + 1 < 10 => {
                thread::sleep(Duration::from_millis(100));
            }
            Err(_) => return ServiceBuildProbe::Unavailable,
        }
    }
    ServiceBuildProbe::Unavailable
}

/// Determines whether the installed `VeltService` needs an automatic update to match
/// the currently running `velt.exe`. Only an already-installed service is considered;
/// optional first-time installation stays in onboarding / settings.
pub(crate) fn service_update_status() -> ServiceUpdateStatus {
    let Ok(current_exe) = std::env::current_exe() else {
        return ServiceUpdateStatus::Unknown;
    };
    let registration = match query_service_registration() {
        RegistrationQuery::Missing => return ServiceUpdateStatus::NotInstalled,
        RegistrationQuery::Unavailable => return ServiceUpdateStatus::Unknown,
        RegistrationQuery::Found(reg) => reg,
    };
    let configured_exe = parse_service_binary_exe(&registration.binary_path);
    let start_service =
        registration.state == SERVICE_RUNNING || registration.start_type == SERVICE_AUTO_START;
    if !same_executable_path(&configured_exe, &current_exe) {
        return ServiceUpdateStatus::Stale { start_service };
    }
    match registration.state {
        SERVICE_RUNNING => {
            let Some(local_fp) = current_executable_fingerprint() else {
                return ServiceUpdateStatus::Unknown;
            };
            match probe_running_service_fingerprint() {
                ServiceBuildProbe::Fingerprint(remote_fp) if remote_fp == local_fp => {
                    ServiceUpdateStatus::UpToDate
                }
                ServiceBuildProbe::Fingerprint(_) | ServiceBuildProbe::Unsupported => {
                    ServiceUpdateStatus::Stale {
                        start_service: true,
                    }
                }
                ServiceBuildProbe::Unavailable => ServiceUpdateStatus::Unknown,
            }
        }
        // Same path and stopped: the file on disk is already the current app binary, so the
        // next manual/auto start will load the updated service code.
        SERVICE_STOPPED => ServiceUpdateStatus::UpToDate,
        _ => ServiceUpdateStatus::Unknown,
    }
}

fn uninstall_service() -> Result<(), String> {
    let name = HSTRING::from(SERVICE_NAME_STR);
    // SAFETY: Opening local SCM to stop and delete VeltService.
    let scm = OwnedScHandle(
        unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS) }
            .map_err(|e| format!("OpenSCManagerW failed (Administrator required): {e}"))?,
    );

    // SAFETY: Opening existing VeltService handle.
    let service = match unsafe {
        OpenServiceW(
            scm.0,
            PCWSTR(name.as_ptr()),
            SERVICE_STOP | SERVICE_QUERY_STATUS | STANDARD_RIGHT_DELETE,
        )
    } {
        Ok(h) => OwnedScHandle(h),
        Err(err) if (err.code().0 as u32 & 0xffff) == ERROR_SERVICE_DOES_NOT_EXIST.0 => {
            println!("{SERVICE_NAME_STR} is not installed.");
            return Ok(());
        }
        Err(err) => return Err(format!("OpenServiceW failed: {err}")),
    };

    let mut status = SERVICE_STATUS::default();
    // SAFETY: Querying current service state before attempting stop/delete.
    unsafe { QueryServiceStatus(service.0, &mut status) }
        .map_err(|e| format!("QueryServiceStatus failed: {e}"))?;

    if status.dwCurrentState != SERVICE_STOPPED {
        if status.dwCurrentState != SERVICE_STOP_PENDING {
            // SAFETY: Sending SERVICE_CONTROL_STOP to stop the running service.
            unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) }
                .map_err(|e| format!("ControlService(STOP) failed: {e}"))?;
        }

        let deadline = Instant::now() + Duration::from_secs(20);
        while status.dwCurrentState != SERVICE_STOPPED {
            if Instant::now() >= deadline {
                return Err(format!(
                    "{SERVICE_NAME_STR} did not reach SERVICE_STOPPED within 20s (state={}); aborting uninstall.",
                    status.dwCurrentState.0
                ));
            }
            thread::sleep(Duration::from_millis(100));
            // SAFETY: Polling service status while waiting for graceful stop.
            unsafe { QueryServiceStatus(service.0, &mut status) }
                .map_err(|e| format!("QueryServiceStatus failed while stopping: {e}"))?;
        }
    }

    // SAFETY: Service is confirmed SERVICE_STOPPED; safe to delete from SCM.
    unsafe { DeleteService(service.0) }.map_err(|e| format!("DeleteService failed: {e}"))?;
    println!("Uninstalled {SERVICE_NAME_STR}.");
    Ok(())
}

fn query_status() -> Result<(), String> {
    let name = HSTRING::from(SERVICE_NAME_STR);
    // SAFETY: Opening local SCM with read-only connect rights.
    let scm = OwnedScHandle(
        unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }
            .map_err(|e| format!("OpenSCManagerW failed: {e}"))?,
    );

    // SAFETY: Opening VeltService with query-status rights.
    let service = match unsafe { OpenServiceW(scm.0, PCWSTR(name.as_ptr()), SERVICE_QUERY_STATUS) }
    {
        Ok(h) => OwnedScHandle(h),
        Err(err) if (err.code().0 as u32 & 0xffff) == ERROR_SERVICE_DOES_NOT_EXIST.0 => {
            println!("{SERVICE_NAME_STR}: not installed");
            return Ok(());
        }
        Err(err) => return Err(format!("OpenServiceW failed: {err}")),
    };

    let mut status = SERVICE_STATUS::default();
    // SAFETY: Querying current service state into stack-allocated SERVICE_STATUS.
    unsafe { QueryServiceStatus(service.0, &mut status) }
        .map_err(|e| format!("QueryServiceStatus failed: {e}"))?;

    let state = match status.dwCurrentState {
        SERVICE_STOPPED => "stopped",
        SERVICE_START_PENDING => "start_pending",
        SERVICE_STOP_PENDING => "stop_pending",
        SERVICE_RUNNING => "running",
        other => {
            println!("{SERVICE_NAME_STR}: state({})", other.0);
            return Ok(());
        }
    };
    println!("{SERVICE_NAME_STR}: {state}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_arg_parsing_covers_all_modes() {
        assert_eq!(
            parse_cli_args::<[&str; 0], _>([]),
            Ok(CliAction::RunAsService)
        );
        assert_eq!(
            parse_cli_args([SERVICE_RUN_FLAG]),
            Ok(CliAction::RunAsService)
        );
        assert_eq!(
            parse_cli_args([SERVICE_CONSOLE_FLAG]),
            Ok(CliAction::Console)
        );
        assert_eq!(
            parse_cli_args([SERVICE_INSTALL_FLAG]),
            Ok(CliAction::Install { start: false })
        );
        assert_eq!(
            parse_cli_args([SERVICE_INSTALL_FLAG, "--start"]),
            Ok(CliAction::Install { start: true })
        );
        assert_eq!(
            parse_cli_args([SERVICE_UNINSTALL_FLAG]),
            Ok(CliAction::Uninstall)
        );
        assert_eq!(parse_cli_args([SERVICE_STATUS_FLAG]), Ok(CliAction::Status));
        assert_eq!(parse_cli_args([SERVICE_HELP_FLAG]), Ok(CliAction::Help));
        assert!(parse_cli_args(["--service-bogus"]).is_err());
    }

    #[test]
    fn service_binary_path_targets_embedded_mode() {
        let p = Path::new(r"C:\Program Files\Velt\velt.exe");
        assert_eq!(
            format_service_binary_path(p),
            r#""C:\Program Files\Velt\velt.exe" --service"#
        );
        let already = Path::new(r#""C:\Velt\velt.exe""#);
        assert_eq!(
            format_service_binary_path(already),
            r#""C:\Velt\velt.exe" --service"#
        );
    }

    #[test]
    fn dispatch_cli_ignores_regular_desktop_launches() {
        assert!(dispatch_cli(&[]).is_none());
        assert!(dispatch_cli(&[std::ffi::OsString::from("--minimized")]).is_none());
        assert!(dispatch_cli(&[std::ffi::OsString::from("--apply-update")]).is_none());
    }

    #[test]
    fn status_query_succeeds_or_reports_not_installed() {
        // Safe read-only SCM check in non-elevated test runner.
        let _ = query_status();
    }

    #[test]
    fn service_binary_path_and_update_status_helpers_are_consistent() {
        assert_eq!(
            parse_service_binary_exe(r#""C:\Program Files\Velt\velt.exe" --service"#),
            PathBuf::from(r"C:\Program Files\Velt\velt.exe")
        );
        assert_eq!(
            parse_service_binary_exe(r"C:\Velt\velt.exe --service"),
            PathBuf::from(r"C:\Velt\velt.exe")
        );
        assert!(same_executable_path(
            Path::new(r"C:\Program Files\Velt\velt.exe"),
            Path::new(r"c:/program files/velt/Velt.EXE")
        ));
        assert!(!same_executable_path(
            Path::new(r"C:\Velt\velt.exe"),
            Path::new(r"D:\Velt\velt.exe")
        ));
        // Must never panic or prompt when querying SCM in an unprivileged test process.
        let _ = service_update_status();
    }
}
