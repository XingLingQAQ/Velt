//! Away-mode detection, completion/threshold alert rules, DPAPI secret protection,
//! WinHTTP webhook delivery (8 presets), and optional post-alert power actions.
//!
//! Pure user-mode Win32 APIs (zero custom drivers, zero third-party HTTP/JSON crates).

use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;

use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INVALID_DATA, ERROR_INVALID_PARAMETER, ERROR_NOT_ENOUGH_MEMORY,
    GetLastError, HLOCAL, LocalFree,
};
use windows::Win32::Networking::WinHttp::{
    URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD,
    WINHTTP_ADDREQ_FLAG_REPLACE, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect,
    WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts,
};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::Win32::Security::SE_SHUTDOWN_NAME;
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::{
    EWX_POWEROFF, EWX_SHUTDOWN, ExitWindowsEx, LockWorkStation, SHTDN_REASON_FLAG_PLANNED,
    SHTDN_REASON_MAJOR_APPLICATION, SHTDN_REASON_MINOR_OTHER,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use crate::CoreError;
use crate::plus::process_power::acquire_privilege;

const DPAPI_ENTROPY: &[u8] = b"VeltPlus.WebhookSecret.v1";
const MAX_SECRET_BYTES: usize = 16 * 1024;
const MAX_RESPONSE_PREVIEW_BYTES: usize = 1024;
const WINHTTP_TIMEOUT_RESOLVE_MS: i32 = 5_000;
const WINHTTP_TIMEOUT_CONNECT_MS: i32 = 5_000;
const WINHTTP_TIMEOUT_SEND_MS: i32 = 10_000;
const WINHTTP_TIMEOUT_RECEIVE_MS: i32 = 10_000;

// --- Away-Mode Idle Detection ---

/// Returns milliseconds elapsed since the last keyboard or mouse input in the current
/// interactive session using `GetLastInputInfo` + `GetTickCount` (wrap-safe).
pub fn query_idle_duration_ms() -> Option<u64> {
    let mut lii = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: lii.cbSize is initialized to size_of::<LASTINPUTINFO>().
    if !unsafe { GetLastInputInfo(&mut lii) }.as_bool() {
        return None;
    }
    // SAFETY: GetTickCount is a stateless Win32 timer query matching LASTINPUTINFO::dwTime's 32-bit domain.
    let now_tick = unsafe { GetTickCount() };
    Some(u64::from(now_tick.wrapping_sub(lii.dwTime)))
}

// --- DPAPI Secret Protection for Webhook URLs & Tokens ---

fn volatile_zero(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        // SAFETY: `b` is a valid mutable reference to an initialized u8.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Encrypts a UTF-8 secret (e.g. Webhook URL or Bearer token) for the current Windows user
/// using DPAPI (`CryptProtectData` with `CRYPTPROTECT_UI_FORBIDDEN` and app entropy).
pub fn dpapi_protect(plaintext: &[u8]) -> Result<Vec<u8>, CoreError> {
    if plaintext.is_empty() || plaintext.len() > MAX_SECRET_BYTES {
        return Err(CoreError::Win32(ERROR_INVALID_PARAMETER.0));
    }
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: plaintext.len() as u32,
        pbData: plaintext.as_ptr().cast_mut(),
    };
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: DPAPI_ENTROPY.len() as u32,
        pbData: DPAPI_ENTROPY.as_ptr().cast_mut(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();

    // SAFETY: in_blob and entropy remain valid for the duration of CryptProtectData;
    // out_blob.pbData is allocated by Windows and freed via LocalFree below.
    unsafe {
        CryptProtectData(
            &in_blob,
            PCWSTR::null(),
            Some(&entropy),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    }
    .map_err(map_win_err)?;

    if out_blob.pbData.is_null() {
        return Err(CoreError::Win32(ERROR_INVALID_DATA.0));
    }
    // SAFETY: out_blob.pbData points to out_blob.cbData valid bytes allocated by CryptProtectData.
    let result =
        unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) }.to_vec();
    // SAFETY: Freeing DPAPI output buffer with LocalFree as required by Win32 docs.
    let _ = unsafe { LocalFree(Some(HLOCAL(out_blob.pbData.cast()))) };
    Ok(result)
}

/// Decrypts a DPAPI-protected blob created by [`dpapi_protect`] for the current Windows user.
pub fn dpapi_unprotect(ciphertext: &[u8]) -> Result<Vec<u8>, CoreError> {
    if ciphertext.is_empty() || ciphertext.len() > MAX_SECRET_BYTES * 4 {
        return Err(CoreError::Win32(ERROR_INVALID_PARAMETER.0));
    }
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: ciphertext.len() as u32,
        pbData: ciphertext.as_ptr().cast_mut(),
    };
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: DPAPI_ENTROPY.len() as u32,
        pbData: DPAPI_ENTROPY.as_ptr().cast_mut(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();

    // SAFETY: in_blob and entropy remain valid for the duration of CryptUnprotectData;
    // out_blob.pbData is allocated by Windows, wiped, and freed via LocalFree below.
    unsafe {
        CryptUnprotectData(
            &in_blob,
            None,
            Some(&entropy),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    }
    .map_err(map_win_err)?;

    if out_blob.pbData.is_null() {
        return Err(CoreError::Win32(ERROR_INVALID_DATA.0));
    }
    // SAFETY: out_blob.pbData points to out_blob.cbData valid writable bytes.
    let raw_slice =
        unsafe { std::slice::from_raw_parts_mut(out_blob.pbData, out_blob.cbData as usize) };
    let result = raw_slice.to_vec();
    volatile_zero(raw_slice);
    // SAFETY: Freeing DPAPI output buffer with LocalFree as required by Win32 docs.
    let _ = unsafe { LocalFree(Some(HLOCAL(out_blob.pbData.cast()))) };
    Ok(result)
}

/// Encodes raw bytes as lowercase hexadecimal for safe persistence in INI/JSON config files.
pub fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Decodes a hexadecimal string created by [`encode_hex`].
pub fn decode_hex(hex: &str) -> Result<Vec<u8>, CoreError> {
    let bytes = hex.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return Err(CoreError::Win32(ERROR_INVALID_DATA.0));
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let hi = hex_nibble(pair[0]).ok_or(CoreError::Win32(ERROR_INVALID_DATA.0))?;
        let lo = hex_nibble(pair[1]).ok_or(CoreError::Win32(ERROR_INVALID_DATA.0))?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

// --- 8 Webhook Presets & Payload Formatting ---

/// Supported webhook payload presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebhookPreset {
    GenericJson,
    Discord,
    Slack,
    Telegram,
    Bark,
    Ntfy,
    Feishu,
    WeCom,
}

impl WebhookPreset {
    pub const fn label(self) -> &'static str {
        match self {
            Self::GenericJson => "Generic JSON",
            Self::Discord => "Discord",
            Self::Slack => "Slack",
            Self::Telegram => "Telegram",
            Self::Bark => "Bark",
            Self::Ntfy => "ntfy",
            Self::Feishu => "Feishu / Lark",
            Self::WeCom => "WeCom",
        }
    }
}

/// Alert severity attached to outbound notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertSeverity {
    Info,
    Warning,
    Critical,
}

impl AlertSeverity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Critical => "critical",
        }
    }

    const fn ntfy_priority(self) -> &'static str {
        match self {
            Self::Info => "default",
            Self::Warning => "high",
            Self::Critical => "urgent",
        }
    }
}

/// Webhook endpoint configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebhookConfig {
    pub preset: WebhookPreset,
    pub url: String,
    /// Optional Bearer token (sent as `Authorization: Bearer <token>`).
    pub bearer_token: Option<String>,
    /// Optional target identifier (e.g. Telegram `chat_id`).
    pub target_id: Option<String>,
    /// Allow plain `http://` (useful for local/LAN `ntfy` or self-hosted endpoints).
    pub allow_insecure_http: bool,
}

/// Outbound notification content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertNotification {
    pub title: String,
    pub message: String,
    pub severity: AlertSeverity,
    pub timestamp_unix: u64,
}

/// Result of a WinHTTP webhook POST attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebhookDeliveryResult {
    pub status_code: u16,
    pub succeeded: bool,
    pub response_preview: String,
}

fn escape_json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

fn sanitize_header_value(s: &str) -> String {
    s.chars()
        .filter(|&c| c != '\r' && c != '\n' && c != '\0')
        .collect()
}

/// Formats the HTTP request body and `Content-Type` for a given [`WebhookPreset`].
pub fn format_webhook_payload(
    config: &WebhookConfig,
    notif: &AlertNotification,
) -> (String, &'static str) {
    let title = escape_json_str(&notif.title);
    let msg = escape_json_str(&notif.message);
    let sev = notif.severity.as_str();
    match config.preset {
        WebhookPreset::GenericJson => (
            format!(
                "{{\"source\":\"Velt+\",\"severity\":\"{sev}\",\"title\":\"{title}\",\"message\":\"{msg}\",\"timestamp_unix\":{}}}",
                notif.timestamp_unix
            ),
            "application/json; charset=utf-8",
        ),
        WebhookPreset::Discord => (
            format!("{{\"content\":\"**{title}**\\n{msg}\"}}"),
            "application/json; charset=utf-8",
        ),
        WebhookPreset::Slack => (
            format!("{{\"text\":\"*{title}*\\n{msg}\"}}"),
            "application/json; charset=utf-8",
        ),
        WebhookPreset::Telegram => {
            if let Some(chat_id) = config.target_id.as_deref().filter(|s| !s.is_empty()) {
                let cid = escape_json_str(chat_id);
                (
                    format!("{{\"chat_id\":\"{cid}\",\"text\":\"{title}\\n{msg}\"}}"),
                    "application/json; charset=utf-8",
                )
            } else {
                (
                    format!("{{\"text\":\"{title}\\n{msg}\"}}"),
                    "application/json; charset=utf-8",
                )
            }
        }
        WebhookPreset::Bark => (
            format!("{{\"title\":\"{title}\",\"body\":\"{msg}\",\"group\":\"Velt+\"}}"),
            "application/json; charset=utf-8",
        ),
        WebhookPreset::Ntfy => (notif.message.clone(), "text/plain; charset=utf-8"),
        WebhookPreset::Feishu => (
            format!("{{\"msg_type\":\"text\",\"content\":{{\"text\":\"{title}\\n{msg}\"}}}}"),
            "application/json; charset=utf-8",
        ),
        WebhookPreset::WeCom => (
            format!("{{\"msgtype\":\"text\",\"text\":{{\"content\":\"{title}\\n{msg}\"}}}}"),
            "application/json; charset=utf-8",
        ),
    }
}

// --- WinHTTP Delivery ---

struct WinHttpHandle(*mut c_void);

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: self.0 is a valid WinHTTP handle owned exclusively by this guard.
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

struct ParsedWebhookUrl {
    host: String,
    port: u16,
    path_and_query: String,
    is_https: bool,
}

fn parse_webhook_url(url: &str, allow_insecure_http: bool) -> Result<ParsedWebhookUrl, CoreError> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.len() > 4096 || trimmed.contains(['\r', '\n', '\0']) {
        return Err(CoreError::Win32(ERROR_INVALID_PARAMETER.0));
    }
    let wide: Vec<u16> = trimmed.encode_utf16().collect();
    let mut host_buf = vec![0u16; 512];
    let mut path_buf = vec![0u16; 2048];
    let mut extra_buf = vec![0u16; 2048];

    let mut comps = URL_COMPONENTS {
        dwStructSize: size_of::<URL_COMPONENTS>() as u32,
        lpszHostName: PWSTR(host_buf.as_mut_ptr()),
        dwHostNameLength: host_buf.len() as u32,
        lpszUrlPath: PWSTR(path_buf.as_mut_ptr()),
        dwUrlPathLength: path_buf.len() as u32,
        lpszExtraInfo: PWSTR(extra_buf.as_mut_ptr()),
        dwExtraInfoLength: extra_buf.len() as u32,
        ..Default::default()
    };

    // SAFETY: `windows-rs` passes `wide.len()` as `dwUrlLength` (non-zero, bounded <= 4096) and
    // `0` as `dwFlags`; `wide` and mutable component buffers remain valid during WinHttpCrackUrl.
    unsafe { WinHttpCrackUrl(&wide, 0, &mut comps) }.map_err(map_win_err)?;

    const SCHEME_HTTP: i32 = 1;
    const SCHEME_HTTPS: i32 = 2;
    let is_https = match comps.nScheme.0 {
        SCHEME_HTTPS => true,
        SCHEME_HTTP if allow_insecure_http => false,
        _ => return Err(CoreError::Win32(ERROR_INVALID_PARAMETER.0)),
    };

    let host_len = (comps.dwHostNameLength as usize).min(host_buf.len());
    let host = String::from_utf16_lossy(&host_buf[..host_len]);
    if host.is_empty() {
        return Err(CoreError::Win32(ERROR_INVALID_PARAMETER.0));
    }
    let path_len = (comps.dwUrlPathLength as usize).min(path_buf.len());
    let extra_len = (comps.dwExtraInfoLength as usize).min(extra_buf.len());
    let mut path_and_query = String::from_utf16_lossy(&path_buf[..path_len]);
    if path_and_query.is_empty() {
        path_and_query.push('/');
    }
    if extra_len > 0 {
        path_and_query.push_str(&String::from_utf16_lossy(&extra_buf[..extra_len]));
    }

    Ok(ParsedWebhookUrl {
        host,
        port: comps.nPort,
        path_and_query,
        is_https,
    })
}

/// Sends an alert notification via WinHTTP POST using the configured [`WebhookPreset`].
pub fn send_webhook_notification(
    config: &WebhookConfig,
    notif: &AlertNotification,
) -> Result<WebhookDeliveryResult, CoreError> {
    let parsed = parse_webhook_url(&config.url, config.allow_insecure_http)?;
    let (body, content_type) = format_webhook_payload(config, notif);

    // SAFETY: Opening WinHTTP session with automatic OS proxy detection.
    let session_raw = unsafe {
        WinHttpOpen(
            w!("VeltPlus/1.0"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    };
    if session_raw.is_null() {
        return Err(last_win32_err());
    }
    let session = WinHttpHandle(session_raw);

    // SAFETY: Setting explicit timeouts on owned WinHTTP session handle.
    unsafe {
        WinHttpSetTimeouts(
            session.0,
            WINHTTP_TIMEOUT_RESOLVE_MS,
            WINHTTP_TIMEOUT_CONNECT_MS,
            WINHTTP_TIMEOUT_SEND_MS,
            WINHTTP_TIMEOUT_RECEIVE_MS,
        )
    }
    .map_err(map_win_err)?;

    let host_w = HSTRING::from(&parsed.host);
    // SAFETY: session.0 is valid; host_w is NUL-terminated.
    let conn_raw = unsafe { WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), parsed.port, 0) };
    if conn_raw.is_null() {
        return Err(last_win32_err());
    }
    let conn = WinHttpHandle(conn_raw);

    let path_w = HSTRING::from(&parsed.path_and_query);
    let req_flags = if parsed.is_https {
        WINHTTP_FLAG_SECURE
    } else {
        windows::Win32::Networking::WinHttp::WINHTTP_OPEN_REQUEST_FLAGS(0)
    };
    // SAFETY: conn.0 is valid; POST and path_w are NUL-terminated.
    let req_raw = unsafe {
        WinHttpOpenRequest(
            conn.0,
            w!("POST"),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            req_flags,
        )
    };
    if req_raw.is_null() {
        return Err(last_win32_err());
    }
    let req = WinHttpHandle(req_raw);

    let mut headers = format!("Content-Type: {content_type}\r\n");
    if let Some(tok) = config.bearer_token.as_deref().filter(|s| !s.is_empty()) {
        let safe_tok = sanitize_header_value(tok);
        if !safe_tok.is_empty() {
            headers.push_str(&format!("Authorization: Bearer {safe_tok}\r\n"));
        }
    }
    if config.preset == WebhookPreset::Ntfy {
        let safe_title = sanitize_header_value(&notif.title);
        if !safe_title.is_empty() {
            headers.push_str(&format!("Title: {safe_title}\r\n"));
        }
        headers.push_str(&format!("Priority: {}\r\n", notif.severity.ntfy_priority()));
    }

    let headers_w: Vec<u16> = headers.encode_utf16().collect();
    // SAFETY: req.0 is valid and headers_w slice length matches UTF-16 code units.
    unsafe {
        WinHttpAddRequestHeaders(
            req.0,
            &headers_w,
            WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
        )
    }
    .map_err(map_win_err)?;

    let body_bytes = body.as_bytes();
    let body_len =
        u32::try_from(body_bytes.len()).map_err(|_| CoreError::Win32(ERROR_NOT_ENOUGH_MEMORY.0))?;
    // SAFETY: req.0 is valid; body_bytes remains live for the synchronous WinHttpSendRequest call.
    unsafe {
        WinHttpSendRequest(
            req.0,
            None,
            Some(body_bytes.as_ptr().cast::<c_void>()),
            body_len,
            body_len,
            0,
        )
    }
    .map_err(map_win_err)?;

    // SAFETY: Waiting for response headers on our owned WinHTTP request handle.
    unsafe { WinHttpReceiveResponse(req.0, std::ptr::null_mut()) }.map_err(map_win_err)?;

    let mut status_code: u32 = 0;
    let mut status_size = size_of::<u32>() as u32;
    // SAFETY: Querying numeric HTTP status code into writable u32.
    unsafe {
        WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status_code).cast::<c_void>()),
            &mut status_size,
            std::ptr::null_mut(),
        )
    }
    .map_err(map_win_err)?;

    let mut preview = Vec::new();
    while preview.len() < MAX_RESPONSE_PREVIEW_BYTES {
        let mut avail = 0u32;
        // SAFETY: Querying available unread response bytes.
        if unsafe { WinHttpQueryDataAvailable(req.0, &mut avail) }.is_err() || avail == 0 {
            break;
        }
        let to_read = (avail as usize).min(MAX_RESPONSE_PREVIEW_BYTES - preview.len());
        let mut chunk = vec![0u8; to_read];
        let mut read = 0u32;
        // SAFETY: chunk has capacity `to_read`.
        if unsafe {
            WinHttpReadData(
                req.0,
                chunk.as_mut_ptr().cast::<c_void>(),
                to_read as u32,
                &mut read,
            )
        }
        .is_err()
            || read == 0
        {
            break;
        }
        preview.extend_from_slice(&chunk[..(read as usize).min(to_read)]);
    }

    let code = u16::try_from(status_code).unwrap_or(0);
    Ok(WebhookDeliveryResult {
        status_code: code,
        succeeded: (200..300).contains(&code),
        response_preview: String::from_utf8_lossy(&preview).trim().to_owned(),
    })
}

// --- Optional Post-Alert Power Actions ---

/// Power action optionally executed after an alert rule fires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostAlertAction {
    None,
    LockWorkstation,
    Sleep,
    Hibernate,
    Shutdown,
}

/// Executes an optional post-alert power action (`LockWorkstation`, `Sleep`, `Hibernate`, `Shutdown`).
pub fn execute_post_alert_action(action: PostAlertAction) -> Result<(), CoreError> {
    match action {
        PostAlertAction::None => Ok(()),
        PostAlertAction::LockWorkstation => {
            // SAFETY: Standard Win32 interactive session lock.
            unsafe { LockWorkStation() }.map_err(map_win_err)
        }
        PostAlertAction::Sleep => {
            let _guard = acquire_privilege(SE_SHUTDOWN_NAME).ok_or(CoreError::AccessDenied)?;
            // SAFETY: Invoking system sleep with SeShutdownPrivilege enabled on current thread.
            if unsafe { SetSuspendState(false, false, false) } {
                Ok(())
            } else {
                Err(last_win32_err())
            }
        }
        PostAlertAction::Hibernate => {
            let _guard = acquire_privilege(SE_SHUTDOWN_NAME).ok_or(CoreError::AccessDenied)?;
            // SAFETY: Invoking system hibernate with SeShutdownPrivilege enabled on current thread.
            if unsafe { SetSuspendState(true, false, false) } {
                Ok(())
            } else {
                Err(last_win32_err())
            }
        }
        PostAlertAction::Shutdown => {
            let _guard = acquire_privilege(SE_SHUTDOWN_NAME).ok_or(CoreError::AccessDenied)?;
            // SAFETY: Invoking planned system shutdown with SeShutdownPrivilege enabled.
            unsafe {
                ExitWindowsEx(
                    EWX_SHUTDOWN | EWX_POWEROFF,
                    SHTDN_REASON_MAJOR_APPLICATION
                        | SHTDN_REASON_MINOR_OTHER
                        | SHTDN_REASON_FLAG_PLANNED,
                )
            }
            .map_err(map_win_err)
        }
    }
}

// --- Pure Stateful Away-Mode & Completion Rule Engine ---

/// Trigger condition evaluated on each telemetry tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlertRuleKind {
    /// Fires when the watched PID is no longer alive (or its create_time changed due to PID reuse).
    ProcessExit {
        pid: u32,
        expected_create_time: Option<u64>,
        process_name: String,
    },
    /// Fires when CPU (and optionally GPU) stays at or below threshold for `sustained_secs`.
    LowLoadSustained {
        max_cpu_percent: u8,
        max_gpu_percent: Option<u8>,
        sustained_secs: u32,
    },
    /// Fires when CPU or GPU temperature meets or exceeds threshold for `sustained_secs`.
    HighTemperatureSustained {
        min_temp_celsius: i32,
        sustained_secs: u32,
    },
    /// Fires when memory usage meets or exceeds threshold for `sustained_secs`.
    HighMemorySustained {
        min_memory_percent: u8,
        sustained_secs: u32,
    },
}

/// User-configured alert rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertRule {
    pub id: u64,
    pub name: String,
    pub enabled: bool,
    pub kind: AlertRuleKind,
    pub severity: AlertSeverity,
    pub only_when_away: bool,
    pub away_threshold_secs: u32,
    pub cooldown_secs: u32,
    pub one_shot: bool,
    pub post_action: PostAlertAction,
}

/// Snapshot of system state passed to [`AlertEngine::evaluate`] each tick.
#[derive(Debug, Clone, Default)]
pub struct AlertTelemetrySample {
    /// Monotonic elapsed seconds (e.g. from an `Instant` anchor).
    pub now_secs: u64,
    /// Wall-clock Unix timestamp (seconds) for outbound webhook payloads.
    pub timestamp_unix: u64,
    /// Seconds since last user input (from [`query_idle_duration_ms`]).
    pub idle_secs: u64,
    pub cpu_percent: u8,
    pub gpu_percent: Option<u8>,
    pub memory_percent: u8,
    pub max_temp_celsius: Option<i32>,
    /// Live processes mapped `pid -> optional creation FILETIME` for PID-reuse-safe exit checks.
    pub alive_processes: HashMap<u32, Option<u64>>,
}

/// Output emitted when a rule fires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggeredAlert {
    pub rule_id: u64,
    pub notification: AlertNotification,
    pub post_action: PostAlertAction,
}

#[derive(Debug, Default, Clone)]
struct RuleRuntimeState {
    condition_since_secs: Option<u64>,
    last_fired_secs: Option<u64>,
    seen_process_alive: bool,
}

/// Stateful evaluator for away-mode, completion, and threshold alert rules.
#[derive(Debug, Default)]
pub struct AlertEngine {
    rules: Vec<AlertRule>,
    states: HashMap<u64, RuleRuntimeState>,
}

impl AlertEngine {
    pub fn new(rules: Vec<AlertRule>) -> Self {
        Self {
            rules,
            states: HashMap::new(),
        }
    }

    pub fn rules(&self) -> &[AlertRule] {
        &self.rules
    }

    pub fn upsert_rule(&mut self, rule: AlertRule) {
        let id = rule.id;
        if let Some(existing) = self.rules.iter_mut().find(|r| r.id == id) {
            *existing = rule;
            self.states.remove(&id);
        } else {
            self.rules.push(rule);
        }
    }

    pub fn remove_rule(&mut self, rule_id: u64) {
        self.rules.retain(|r| r.id != rule_id);
        self.states.remove(&rule_id);
    }

    /// Clears all in-progress sustained condition timers (e.g. when pausing/resuming
    /// the alert engine) while preserving cooldown timestamps and observed-alive flags.
    pub fn reset_condition_states(&mut self) {
        for state in self.states.values_mut() {
            state.condition_since_secs = None;
        }
    }

    /// Updates `away_threshold_secs` on all rules in place without clearing runtime
    /// state such as `seen_process_alive` or cooldown timestamps.
    pub fn set_all_away_thresholds(&mut self, away_threshold_secs: u32) {
        for rule in &mut self.rules {
            rule.away_threshold_secs = away_threshold_secs;
        }
    }

    /// Toggles a rule's enabled flag without discarding its cooldown timestamp.
    /// Clears any in-progress sustained timer (and clears `seen_process_alive` when
    /// disabling so re-enabling starts fresh unless the caller explicitly re-verifies).
    pub fn set_rule_enabled(&mut self, rule_id: u64, enabled: bool) -> Option<AlertRule> {
        let rule = self.rules.iter_mut().find(|r| r.id == rule_id)?;
        rule.enabled = enabled;
        if let Some(state) = self.states.get_mut(&rule_id) {
            state.condition_since_secs = None;
            if !enabled {
                state.seen_process_alive = false;
            }
        }
        Some(rule.clone())
    }

    /// Marks a `ProcessExit` rule's target process as already observed alive (for example,
    /// immediately after validating the PID against the current live snapshot at creation time).
    pub fn mark_process_observed_alive(&mut self, rule_id: u64) {
        if self
            .rules
            .iter()
            .any(|r| r.id == rule_id && matches!(r.kind, AlertRuleKind::ProcessExit { .. }))
        {
            self.states.entry(rule_id).or_default().seen_process_alive = true;
        }
    }

    /// Evaluates all enabled rules against `sample` and returns any alerts triggered on this tick.
    pub fn evaluate(&mut self, sample: &AlertTelemetrySample) -> Vec<TriggeredAlert> {
        self.evaluate_with_cpu_ready(sample, true)
    }

    /// Evaluates enabled rules against `sample`; when `cpu_ready` is `false`, CPU-based
    /// `LowLoadSustained` rules are skipped rather than evaluated with a synthetic CPU reading.
    pub fn evaluate_with_cpu_ready(
        &mut self,
        sample: &AlertTelemetrySample,
        cpu_ready: bool,
    ) -> Vec<TriggeredAlert> {
        let mut fired = Vec::new();

        for rule in &mut self.rules {
            if !rule.enabled {
                continue;
            }
            let state = self.states.entry(rule.id).or_default();
            if !cpu_ready && matches!(rule.kind, AlertRuleKind::LowLoadSustained { .. }) {
                state.condition_since_secs = None;
                continue;
            }

            let (condition_met, sustained_required, detail) = match &rule.kind {
                AlertRuleKind::ProcessExit {
                    pid,
                    expected_create_time,
                    process_name,
                } => {
                    let is_same_alive = match sample.alive_processes.get(pid) {
                        Some(live_ct) => match (expected_create_time, live_ct) {
                            (Some(exp), Some(actual)) => exp == actual,
                            _ => true,
                        },
                        None => false,
                    };
                    if is_same_alive {
                        state.seen_process_alive = true;
                        (false, 0u32, String::new())
                    } else if state.seen_process_alive {
                        (
                            true,
                            0u32,
                            format!("Process {process_name} (PID {pid}) has exited."),
                        )
                    } else {
                        (false, 0u32, String::new())
                    }
                }
                AlertRuleKind::LowLoadSustained {
                    max_cpu_percent,
                    max_gpu_percent,
                    sustained_secs,
                } => {
                    let cpu_low = sample.cpu_percent <= *max_cpu_percent;
                    let gpu_low = match (max_gpu_percent, sample.gpu_percent) {
                        (Some(max_g), Some(cur_g)) => cur_g <= *max_g,
                        (Some(_), None) => false,
                        (None, _) => true,
                    };
                    (
                        cpu_low && gpu_low,
                        *sustained_secs,
                        format!(
                            "System load stayed low (CPU {}%{}) for {}s.",
                            sample.cpu_percent,
                            sample
                                .gpu_percent
                                .map(|g| format!(", GPU {g}%"))
                                .unwrap_or_default(),
                            sustained_secs
                        ),
                    )
                }
                AlertRuleKind::HighTemperatureSustained {
                    min_temp_celsius,
                    sustained_secs,
                } => {
                    let hot = sample
                        .max_temp_celsius
                        .is_some_and(|t| t >= *min_temp_celsius);
                    (
                        hot,
                        *sustained_secs,
                        format!(
                            "Hardware temperature reached {}°C (threshold {}°C) for {}s.",
                            sample.max_temp_celsius.unwrap_or(*min_temp_celsius),
                            min_temp_celsius,
                            sustained_secs
                        ),
                    )
                }
                AlertRuleKind::HighMemorySustained {
                    min_memory_percent,
                    sustained_secs,
                } => {
                    let high = sample.memory_percent >= *min_memory_percent;
                    (
                        high,
                        *sustained_secs,
                        format!(
                            "Memory usage reached {}% (threshold {}%) for {}s.",
                            sample.memory_percent, min_memory_percent, sustained_secs
                        ),
                    )
                }
            };

            if !condition_met {
                state.condition_since_secs = None;
                continue;
            }

            let since = *state.condition_since_secs.get_or_insert(sample.now_secs);
            let elapsed = sample.now_secs.saturating_sub(since);
            if elapsed < u64::from(sustained_required) {
                continue;
            }

            if rule.only_when_away && sample.idle_secs < u64::from(rule.away_threshold_secs) {
                continue;
            }

            if let Some(last) = state.last_fired_secs
                && sample.now_secs.saturating_sub(last) < u64::from(rule.cooldown_secs)
            {
                continue;
            }

            state.last_fired_secs = Some(sample.now_secs);
            if rule.one_shot {
                rule.enabled = false;
            }

            fired.push(TriggeredAlert {
                rule_id: rule.id,
                notification: AlertNotification {
                    title: format!("[Velt+] {}", rule.name),
                    message: detail,
                    severity: rule.severity,
                    timestamp_unix: sample.timestamp_unix,
                },
                post_action: rule.post_action,
            });
        }

        fired
    }
}

fn map_win_err(err: windows::core::Error) -> CoreError {
    let code = err.code().0 as u32 & 0xffff;
    if code == ERROR_ACCESS_DENIED.0 {
        CoreError::AccessDenied
    } else {
        CoreError::Win32(code)
    }
}

fn last_win32_err() -> CoreError {
    // SAFETY: Reading thread-local Win32 error immediately after a failed API call.
    let code = unsafe { GetLastError().0 };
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
    fn dpapi_round_trips_webhook_secret_and_hex_codec() {
        let secret = b"https://discord.com/api/webhooks/12345/super-secret-token";
        let encrypted = dpapi_protect(secret).expect("DPAPI protect failed");
        assert_ne!(encrypted.as_slice(), secret);

        let hex = encode_hex(&encrypted);
        let decoded = decode_hex(&hex).expect("hex decode failed");
        assert_eq!(decoded, encrypted);

        let plaintext = dpapi_unprotect(&decoded).expect("DPAPI unprotect failed");
        assert_eq!(plaintext.as_slice(), secret);
    }

    #[test]
    fn webhook_payload_formats_all_8_presets_and_escapes_json() {
        let notif = AlertNotification {
            title: "Build \"Release\"\nDone".into(),
            message: "Path C:\\out\\app.exe\tOK".into(),
            severity: AlertSeverity::Warning,
            timestamp_unix: 1_700_000_000,
        };
        let presets = [
            WebhookPreset::GenericJson,
            WebhookPreset::Discord,
            WebhookPreset::Slack,
            WebhookPreset::Telegram,
            WebhookPreset::Bark,
            WebhookPreset::Ntfy,
            WebhookPreset::Feishu,
            WebhookPreset::WeCom,
        ];
        for preset in presets {
            let cfg = WebhookConfig {
                preset,
                url: "https://example.com/hook".into(),
                bearer_token: None,
                target_id: Some("987654".into()),
                allow_insecure_http: false,
            };
            let (body, ct) = format_webhook_payload(&cfg, &notif);
            assert!(!body.is_empty());
            if preset == WebhookPreset::Ntfy {
                assert_eq!(ct, "text/plain; charset=utf-8");
            } else {
                assert_eq!(ct, "application/json; charset=utf-8");
                assert!(body.starts_with('{') && body.ends_with('}'));
                assert!(body.contains("C:\\\\out\\\\app.exe\\tOK"));
            }
        }
    }

    #[test]
    fn webhook_url_parser_enforces_https_unless_explicitly_allowed() {
        let https = parse_webhook_url("https://hooks.slack.com/services/a/b?x=1", false).unwrap();
        assert_eq!(https.host, "hooks.slack.com");
        assert_eq!(https.port, 443);
        assert_eq!(https.path_and_query, "/services/a/b?x=1");
        assert!(https.is_https);

        assert!(parse_webhook_url("http://127.0.0.1:8080/topic", false).is_err());
        let http = parse_webhook_url("http://127.0.0.1:8080/topic", true).unwrap();
        assert!(!http.is_https);
        assert_eq!(http.port, 8080);

        assert!(parse_webhook_url("file:///C:/Windows/win.ini", true).is_err());
        assert!(parse_webhook_url("https://example.com/\r\nX-Injected: 1", false).is_err());
    }

    #[test]
    fn alert_engine_handles_away_gating_sustained_timers_cooldown_and_pid_reuse() {
        let mut engine = AlertEngine::new(vec![
            AlertRule {
                id: 1,
                name: "Render Done".into(),
                enabled: true,
                kind: AlertRuleKind::ProcessExit {
                    pid: 4242,
                    expected_create_time: Some(1000),
                    process_name: "blender.exe".into(),
                },
                severity: AlertSeverity::Info,
                only_when_away: true,
                away_threshold_secs: 60,
                cooldown_secs: 300,
                one_shot: true,
                post_action: PostAlertAction::Sleep,
            },
            AlertRule {
                id: 2,
                name: "Thermal High".into(),
                enabled: true,
                kind: AlertRuleKind::HighTemperatureSustained {
                    min_temp_celsius: 85,
                    sustained_secs: 10,
                },
                severity: AlertSeverity::Critical,
                only_when_away: false,
                away_threshold_secs: 0,
                cooldown_secs: 30,
                one_shot: false,
                post_action: PostAlertAction::None,
            },
        ]);

        // Tick 0: blender alive with matching create_time, temp 90C starts timer.
        let mut alive = HashMap::new();
        alive.insert(4242, Some(1000));
        let s0 = AlertTelemetrySample {
            now_secs: 0,
            timestamp_unix: 1000,
            idle_secs: 10,
            cpu_percent: 90,
            gpu_percent: Some(95),
            memory_percent: 50,
            max_temp_celsius: Some(90),
            alive_processes: alive.clone(),
        };
        assert!(engine.evaluate(&s0).is_empty());

        // Tick 10: temp sustained 10s -> rule 2 fires. Blender PID reused with new create_time 2000,
        // but user is NOT away (idle_secs = 20 < 60), so rule 1 holds.
        let mut reused = HashMap::new();
        reused.insert(4242, Some(2000));
        let s10 = AlertTelemetrySample {
            now_secs: 10,
            timestamp_unix: 1010,
            idle_secs: 20,
            max_temp_celsius: Some(88),
            alive_processes: reused.clone(),
            ..s0.clone()
        };
        let fired10 = engine.evaluate(&s10);
        assert_eq!(fired10.len(), 1);
        assert_eq!(fired10[0].rule_id, 2);

        // Tick 20: rule 2 still in cooldown (10 < 30); user now away (idle 70 >= 60) -> rule 1 fires & disables.
        let s20 = AlertTelemetrySample {
            now_secs: 20,
            timestamp_unix: 1020,
            idle_secs: 70,
            max_temp_celsius: Some(90),
            alive_processes: reused,
            ..s0
        };
        let fired20 = engine.evaluate(&s20);
        assert_eq!(fired20.len(), 1);
        assert_eq!(fired20[0].rule_id, 1);
        assert_eq!(fired20[0].post_action, PostAlertAction::Sleep);
        assert!(!engine.rules()[0].enabled);
    }

    #[test]
    fn process_exit_rule_does_not_false_fire_before_observing_process_alive() {
        let mut engine = AlertEngine::new(vec![AlertRule {
            id: 9,
            name: "Never Seen".into(),
            enabled: true,
            kind: AlertRuleKind::ProcessExit {
                pid: 9999,
                expected_create_time: Some(12345),
                process_name: "ghost.exe".into(),
            },
            severity: AlertSeverity::Info,
            only_when_away: false,
            away_threshold_secs: 0,
            cooldown_secs: 60,
            one_shot: true,
            post_action: PostAlertAction::None,
        }]);
        let empty = AlertTelemetrySample::default();
        assert!(engine.evaluate(&empty).is_empty());
        assert!(engine.rules()[0].enabled);
    }

    #[test]
    fn upsert_rule_resets_runtime_state_for_replaced_id() {
        let mut engine = AlertEngine::new(vec![AlertRule {
            id: 42,
            name: "Low Load".into(),
            enabled: true,
            kind: AlertRuleKind::LowLoadSustained {
                max_cpu_percent: 20,
                max_gpu_percent: None,
                sustained_secs: 60,
            },
            severity: AlertSeverity::Info,
            only_when_away: false,
            away_threshold_secs: 0,
            cooldown_secs: 60,
            one_shot: false,
            post_action: PostAlertAction::None,
        }]);

        // Tick 0: starts low-load timer at t=0.
        let s0 = AlertTelemetrySample {
            now_secs: 0,
            cpu_percent: 5,
            max_temp_celsius: Some(90),
            ..Default::default()
        };
        assert!(engine.evaluate(&s0).is_empty());

        // Replace rule 42 with a 10s high-temp rule at t=30; must NOT inherit t=0 timer.
        engine.upsert_rule(AlertRule {
            id: 42,
            name: "High Temp".into(),
            enabled: true,
            kind: AlertRuleKind::HighTemperatureSustained {
                min_temp_celsius: 85,
                sustained_secs: 10,
            },
            severity: AlertSeverity::Critical,
            only_when_away: false,
            away_threshold_secs: 0,
            cooldown_secs: 60,
            one_shot: false,
            post_action: PostAlertAction::None,
        });

        let s30 = AlertTelemetrySample {
            now_secs: 30,
            max_temp_celsius: Some(90),
            ..Default::default()
        };
        assert!(engine.evaluate(&s30).is_empty());

        let s40 = AlertTelemetrySample {
            now_secs: 40,
            max_temp_celsius: Some(90),
            ..Default::default()
        };
        assert_eq!(engine.evaluate(&s40).len(), 1);
    }

    #[test]
    fn unavailable_cpu_resets_low_load_sustained_timer() {
        let mut engine = AlertEngine::new(vec![AlertRule {
            id: 7,
            name: "Low Load".into(),
            enabled: true,
            kind: AlertRuleKind::LowLoadSustained {
                max_cpu_percent: 10,
                max_gpu_percent: None,
                sustained_secs: 60,
            },
            severity: AlertSeverity::Info,
            only_when_away: false,
            away_threshold_secs: 0,
            cooldown_secs: 60,
            one_shot: true,
            post_action: PostAlertAction::None,
        }]);

        let s0 = AlertTelemetrySample {
            now_secs: 0,
            cpu_percent: 2,
            ..Default::default()
        };
        assert!(engine.evaluate_with_cpu_ready(&s0, true).is_empty());

        // CPU unavailable at t=30 must clear the sustained timer rather than bridging across the gap.
        let s30 = AlertTelemetrySample {
            now_secs: 30,
            cpu_percent: 100,
            ..Default::default()
        };
        assert!(engine.evaluate_with_cpu_ready(&s30, false).is_empty());

        // Recovering at t=61 must start a fresh 60s window and NOT fire immediately.
        let s61 = AlertTelemetrySample {
            now_secs: 61,
            cpu_percent: 2,
            ..Default::default()
        };
        assert!(engine.evaluate_with_cpu_ready(&s61, true).is_empty());

        let s121 = AlertTelemetrySample {
            now_secs: 121,
            cpu_percent: 2,
            ..Default::default()
        };
        assert_eq!(engine.evaluate_with_cpu_ready(&s121, true).len(), 1);
    }

    #[test]
    fn set_all_away_thresholds_preserves_process_exit_observed_state() {
        let mut engine = AlertEngine::new(vec![AlertRule {
            id: 11,
            name: "Render".into(),
            enabled: true,
            kind: AlertRuleKind::ProcessExit {
                pid: 4242,
                expected_create_time: Some(999),
                process_name: "blender.exe".into(),
            },
            severity: AlertSeverity::Info,
            only_when_away: true,
            away_threshold_secs: 300,
            cooldown_secs: 60,
            one_shot: true,
            post_action: PostAlertAction::None,
        }]);
        engine.mark_process_observed_alive(11);

        // Process exits while user is still active (idle 60 < 300).
        let s1 = AlertTelemetrySample {
            now_secs: 10,
            idle_secs: 60,
            ..Default::default()
        };
        assert!(engine.evaluate(&s1).is_empty());

        // User lowers away threshold to 60s; must preserve seen_process_alive and fire!
        engine.set_all_away_thresholds(60);
        let s2 = AlertTelemetrySample {
            now_secs: 11,
            idle_secs: 60,
            ..Default::default()
        };
        assert_eq!(engine.evaluate(&s2).len(), 1);
    }

    #[test]
    fn live_idle_duration_query_succeeds() {
        let _ = query_idle_duration_ms();
    }
}
