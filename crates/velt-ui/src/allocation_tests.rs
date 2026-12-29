//! Heap-allocation assertions and shared offscreen render helpers for UI tests.
use super::*;

#[path = "anomaly_allocation_tests.rs"]
mod anomaly_allocation_tests;
#[path = "performance_allocation_tests.rs"]
mod performance_allocation_tests;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static COUNT: Cell<Option<usize>> = const { Cell::new(None) };
}

struct CountingAllocator;

// SAFETY: allocation and deallocation are delegated to System with unchanged layouts.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = COUNT.try_with(|count| {
            if let Some(n) = count.get() {
                count.set(Some(n + 1));
            }
        });
        // SAFETY: forwards the allocator contract unchanged.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: ptr and layout originate from this allocator's System allocation.
        unsafe {
            System.dealloc(ptr, layout);
        }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let _ = COUNT.try_with(|count| {
            if let Some(n) = count.get() {
                count.set(Some(n + 1));
            }
        });
        // SAFETY: forwards the allocator contract unchanged.
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn with_render_window(
    width: i32,
    height: i32,
    test: impl FnOnce(HWND) -> Result<(), Box<dyn std::error::Error>>,
) -> Result<(), Box<dyn std::error::Error>> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_POPUP};
    // SAFETY: STATIC is built in; this test owns the hidden window until rendering finishes.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Velt regression"),
            WS_POPUP,
            0,
            0,
            width,
            height,
            None,
            None,
            None,
            None,
        )?
    };
    let result = test(hwnd);
    // SAFETY: the test closure has finished using its owned window.
    unsafe {
        DestroyWindow(hwnd)?;
    }
    result
}

fn assert_warmed_no_alloc(mut paint: impl FnMut()) {
    paint();
    paint();
    COUNT.with(|count| count.set(Some(0)));
    for _ in 0..3 {
        paint();
    }
    let allocations = COUNT.with(|count| count.replace(None)).unwrap_or(0);
    assert_eq!(
        allocations, 0,
        "warmed rendering must reuse Rust heap storage"
    );
}

fn watch_process() -> velt_core::ProcessSample {
    velt_core::ProcessSample {
        pid: 2000,
        ppid: 4,
        name: "sample.exe".into(),
        group: velt_core::ProcessGroup::App,
        cpu_percent: 25.0,
        private_working_set: 64 * 1024 * 1024,
        working_set_size: 0,
        disk_bytes_per_sec: 4096,
        net_bps: 0,
        threads: 4,
        handles: 80,
        priority_base: 8,
        is_suspended: false,
        session_id: 1,
        commit_bytes: 96 * 1024 * 1024,
        kernel_percent: 5.0,
        user_percent: 20.0,
        read_total_bytes: 0,
        write_total_bytes: 0,
        create_time: 100,
        exe_path: Arc::from("C:\\Apps\\sample.exe"),
        file_description: Arc::from("Sample"),
        window_title: String::new(),
        subprocess_role: None,
        semantic_tag: velt_core::SemanticTag::None,
        user: Arc::from("User"),
        arch: "x64".into(),
        integrity: "中".into(),
        is_efficiency_mode: false,
        is_hung: false,
        has_visible_window: true,
        category: velt_core::ProcessCategory::App,
        gpu_percent: 75.0,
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

#[path = "allocation_tests/allocation_frames.rs"]
mod allocation_frames;
#[path = "allocation_tests/allocation_history_and_widgets.rs"]
mod allocation_history_and_widgets;
#[path = "allocation_tests/allocation_settings.rs"]
mod allocation_settings;
