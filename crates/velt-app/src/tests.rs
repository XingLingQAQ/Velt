//! Unit tests for the Velt application bootstrap and window handlers (extracted from main.rs).
//!
//! The module stays a direct child of the binary crate root so tests can probe
//! private app state through super::* without widening production visibility.

use super::*;

// A hidden, test-owned HWND exercises production painting, hit-testing
// and WindowHandler callbacks. No startup path, worker, single-instance
// guard, preferences, system clipboard or external tasks are involved.
struct InputWindow(HWND);

impl Drop for InputWindow {
    fn drop(&mut self) {
        set_caret_timer(self.0, false);
        set_animation_timer(self.0, false);
        // SAFETY: Only the window created and owned by this test is closed.
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.0);
        }
    }
}

fn input_window() -> windows::core::Result<(VeltApp, InputWindow)> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WS_POPUP};
    velt_core::i18n::set_current_lang(velt_core::i18n::ResolvedLang::ZhCn);
    let mut app = VeltApp::new_with_environment(None, None, None, None, false);
    app.input_probe = Some(InputProbe::default());
    let mut ui = VeltUi::new(96)?;
    ui.resize(1000, 720, 96);
    app.ui = Some(ui);
    app.state
        .apply_snapshot(Arc::new(velt_core::SystemSnapshot {
            timestamp_ms: 1000,
            summary: Default::default(),
            processes: vec![
                make_proc(1001, "alpha.exe", velt_core::ProcessCategory::App),
                make_proc(1002, "beta.exe", velt_core::ProcessCategory::App),
            ],
            ports: [1001, 1002]
                .map(|pid| velt_core::ListeningPort {
                    protocol: velt_core::PortProtocol::Tcp,
                    local_addr: "127.0.0.1".to_owned(),
                    local_port: 8080,
                    pid,
                    process_name: format!("sample-{pid}"),
                    state: "LISTENING",
                })
                .into(),
        }));
    // SAFETY: STATIC is a system class. WS_POPUP without WS_VISIBLE;
    // no message loop, global registration or foreground activation.
    let window = InputWindow(unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt isolated input checks"),
            WS_POPUP,
            0,
            0,
            1000,
            720,
            None,
            None,
            None,
            None,
        )?
    });
    Ok((app, window))
}

fn key(app: &mut VeltApp, hwnd: HWND, vk: u16, ctrl: bool) {
    let modifiers = if ctrl {
        velt_core::HotkeyConfig::CTRL
    } else {
        0
    };
    if !app.on_shortcut_key(hwnd, vk, modifiers) {
        app.on_key_down(hwnd, vk, ctrl);
    }
    app.on_key_up(hwnd, vk, false);
}

fn make_proc(
    pid: u32,
    name: &str,
    category: velt_core::ProcessCategory,
) -> velt_core::ProcessSample {
    use velt_core::{ProcessGroup, ProcessSample};
    ProcessSample {
        pid,
        ppid: 4,
        name: name.to_owned(),
        group: ProcessGroup::Background,
        cpu_percent: 1.0,
        private_working_set: 1024,
        working_set_size: 0,
        disk_bytes_per_sec: 0,
        net_bps: 0,
        threads: 1,
        handles: 10,
        priority_base: 8,
        is_suspended: false,
        session_id: 1,
        commit_bytes: 1024,
        kernel_percent: 0.5,
        user_percent: 0.5,
        read_total_bytes: 0,
        write_total_bytes: 0,
        create_time: 100,
        exe_path: Arc::<str>::from(""),
        file_description: Arc::<str>::from(""),
        window_title: String::new(),
        subprocess_role: None,
        semantic_tag: velt_core::SemanticTag::None,
        user: Arc::<str>::from("user"),
        arch: "x64".to_owned(),
        integrity: "Medium".to_owned(),
        is_efficiency_mode: false,
        is_hung: false,
        has_visible_window: false,
        category,
        gpu_percent: 0.0,
        context_switches: 0,
        hard_faults: 0,
        paged_pool_bytes: 0,
        non_paged_pool_bytes: 0,
        gpu_dedicated_bytes: 0,
        gpu_shared_bytes: 0,
        command_line: Arc::from(""),
        file_version: Arc::from(""),
        webview_host_name: Arc::from(""),
        webview_host_exe_path: Arc::from(""),
    }
}

fn find_action(
    ui: &VeltUi,
    width: i32,
    height: i32,
    matches: impl Fn(&UiAction) -> bool,
) -> Option<(f32, f32, UiAction)> {
    for y in (0..height).step_by(6) {
        for x in (0..width).step_by(8) {
            let action = ui.hit_test(x as f32, y as f32);
            if matches(&action) {
                return Some((x as f32, y as f32, action));
            }
        }
    }
    None
}

use std::time::{Duration, Instant};

fn synthetic_detail(pid: u32) -> velt_core::ProcessDetail {
    velt_core::ProcessDetail {
        pid,
        exe_path: "fake.exe".into(),
        command_line: "test".into(),
        affinity_mask: 1,
        system_affinity_mask: 1,
        priority_class: velt_core::PriorityClass::Normal,
        io_priority: None,
        memory_priority: None,
    }
}

#[path = "tests/detail_and_ui.rs"]
mod detail_and_ui;
#[path = "tests/isolated_input.rs"]
mod isolated_input;
#[path = "tests/isolated_options.rs"]
mod isolated_options;
#[path = "tests/lifecycle.rs"]
mod lifecycle;
