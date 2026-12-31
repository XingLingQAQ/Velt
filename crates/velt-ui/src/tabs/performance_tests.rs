//! Performance tab layout and computation tests.
//!
//! Extracted from the parent module to keep production files focused.

use super::{CpuGrid, compute_memory_composition, memory_bar_segments};
use crate::painter::Rect;

#[test]
fn cpu_grid_adapts_to_count_and_viewport() {
    for count in [0, 1, 4, 6, 8, 12, 16, 20, 24, 32, 64, 128, 256] {
        for (w, h) in [(720.0, 360.0), (360.0, 720.0), (320.5, 120.25)] {
            let r = Rect::new(20.0, 40.0, w, h);
            let grid = CpuGrid::new(r, count);
            assert!(grid.cols * grid.rows >= count);
            for i in 0..count {
                let cell = grid.cell(i);
                assert!(cell.w > 0.0 && cell.h > 0.0);
                assert!(cell.x >= r.x && cell.y >= r.y);
                assert!(cell.x + cell.w <= r.x + r.w);
                assert!(cell.y + cell.h <= r.y + r.h);
                assert_eq!(
                    grid.hit(cell.x + cell.w * 0.5, cell.y + cell.h * 0.5),
                    Some(i)
                );
                assert_eq!(
                    grid.hit(cell.x + cell.w + 0.01, cell.y + cell.h * 0.5),
                    None
                );
            }
            assert_eq!(grid.hit(r.x - 1.0, r.y), None);
            assert_eq!(grid.hit(r.x + r.w, r.y + r.h), None);
        }
    }
    for (count, expected) in [
        (4, (2, 2)),
        (6, (3, 2)),
        (8, (4, 2)),
        (12, (4, 3)),
        (16, (4, 4)),
        (24, (6, 4)),
        (32, (8, 4)),
    ] {
        let grid = CpuGrid::new(Rect::new(0.0, 0.0, 720.0, 360.0), count);
        assert_eq!((grid.cols, grid.rows), expected, "{count} processors");
    }
    let portrait = CpuGrid::new(Rect::new(0.0, 0.0, 360.0, 720.0), 16);
    assert!(portrait.cols < portrait.rows);
}

#[test]
fn cpu_grid_does_not_hit_unused_cells() {
    let grid = CpuGrid::new(Rect::new(0.0, 0.0, 600.0, 300.0), 11);
    for i in grid.count..grid.cols * grid.rows {
        let cell = grid.cell(i);
        assert_eq!(grid.hit(cell.x + 1.0, cell.y + 1.0), None);
    }
    assert_eq!(CpuGrid::default().hit(0.0, 0.0), None);
}

#[test]
fn memory_segments_stay_inside_fractional_and_narrow_bars() {
    for width in [0.0, 0.5, 1.0, 2.0, 3.4, 17.5, 372.25] {
        let bar = Rect::new(20.0, 40.0, width, 6.0);
        for ratios in [
            [0.99, 0.005, 0.005],
            [0.0, 0.5, 0.5],
            [0.33, 0.33, 0.34],
            [1.0, 1.0, 1.0],
        ] {
            let mut right = bar.x;
            for segment in memory_bar_segments(bar, ratios) {
                assert!(segment.x >= right);
                assert!(segment.w >= 0.0);
                assert!(segment.x + segment.w <= bar.x + bar.w + 0.0001);
                right = segment.x + segment.w;
            }
        }
    }
    let sampled_zero = compute_memory_composition(100, 60, 0, 20);
    assert_eq!(sampled_zero.active_used_bytes, 60);
    assert_eq!(sampled_zero.compressed_ratio, 0.0);
}

#[test]
fn memory_composition_does_not_draw_overlapping_system_cache() {
    let gib = 1024_u64 * 1024 * 1024;
    let layout = compute_memory_composition(16 * gib, 10 * gib, 2 * gib, 4 * gib);
    assert_eq!(layout.active_used_bytes, 8 * gib);
    assert_eq!(layout.compressed_bytes, 2 * gib);
    assert_eq!(layout.cache_bytes, 4 * gib);
    assert_eq!(layout.avail_bytes, 6 * gib);
    assert!((layout.active_used_ratio - 0.5).abs() < 1e-5);
    assert!((layout.compressed_ratio - 0.125).abs() < 1e-5);
    assert!((layout.available_ratio - 0.375).abs() < 1e-5);
    assert!(
        layout.active_used_ratio + layout.compressed_ratio + layout.available_ratio <= 1.0 + 1e-5
    );
    assert_eq!(
        layout.active_used_bytes + layout.compressed_bytes + layout.avail_bytes,
        16 * gib
    );

    let clamped = compute_memory_composition(8 * gib, 3 * gib, 5 * gib, 10 * gib);
    assert_eq!(clamped.active_used_bytes, 0);
    assert_eq!(clamped.compressed_bytes, 3 * gib);
    assert_eq!(clamped.avail_bytes, 5 * gib);
    assert_eq!(clamped.cache_bytes, 10 * gib);
    assert!((clamped.available_ratio - 0.625).abs() < 1e-5);

    let zero = compute_memory_composition(0, 100, 50, 20);
    assert_eq!(zero.active_used_ratio, 0.0);
    assert_eq!(zero.compressed_ratio, 0.0);
    assert_eq!(zero.available_ratio, 0.0);
}

#[test]
fn compressed_memory_label_distinguishes_pending_unavailable_permission_and_sampled() {
    let mut buf = String::new();
    super::write_compressed_memory_value(
        &mut buf,
        true,
        Some(512 << 20),
        velt_core::MemoryCompressionStatus::Measured(512 << 20),
        velt_core::ByteUnit::Legacy,
    );
    assert_eq!(buf, "—");

    buf.clear();
    super::write_compressed_memory_value(
        &mut buf,
        false,
        None,
        velt_core::MemoryCompressionStatus::Unavailable,
        velt_core::ByteUnit::Legacy,
    );
    assert_eq!(buf, velt_core::i18n::strings().ui_performance.unavailable);

    buf.clear();
    super::write_compressed_memory_value(
        &mut buf,
        false,
        None,
        velt_core::MemoryCompressionStatus::PermissionDenied,
        velt_core::ByteUnit::Legacy,
    );
    assert_eq!(
        buf,
        velt_core::i18n::strings()
            .ui_performance
            .unavailable_needs_privilege
    );

    buf.clear();
    super::write_compressed_memory_value(
        &mut buf,
        false,
        Some(0),
        velt_core::MemoryCompressionStatus::Measured(0),
        velt_core::ByteUnit::Legacy,
    );
    assert_eq!(buf, "0.0 MB");

    buf.clear();
    super::write_compressed_memory_value(
        &mut buf,
        false,
        Some(512 << 20),
        velt_core::MemoryCompressionStatus::Measured(512 << 20),
        velt_core::ByteUnit::Legacy,
    );
    assert_eq!(buf, "512 MB");
}

#[test]
fn cpu_kernel_user_breakdown_uses_time_basis_when_utility_enabled()
-> Result<(), Box<dyn std::error::Error>> {
    // When cpu_use_utility == true, total_cpu_percent (e.g. 72% Utility) diverges from
    // cpu_time_percent (e.g. 40% Time). Kernel/User breakdown must use the Time basis.
    let mut collector = velt_core::SystemCollector::new_fast()?;
    let mut snap = collector.collect()?;
    let mut proc_item = snap.processes[0].clone();
    proc_item.pid = 100;
    proc_item.name = "work.exe".to_owned();
    proc_item.cpu_percent = 40.0;
    proc_item.kernel_percent = 15.0;
    proc_item.user_percent = 25.0;
    snap.timestamp_ms = 1000;
    snap.summary = velt_core::SystemSummary {
        total_cpu_percent: 72.0,
        cpu_time_percent: Some(40.0),
        cpu_source: velt_core::CpuSource::PdhUtility,
        ..Default::default()
    };
    snap.processes = vec![proc_item];
    snap.ports.clear();

    let mut state = velt_state::AppState::new();
    state.apply_snapshot(std::sync::Arc::new(snap));

    let tot_time = state
        .latest
        .as_ref()
        .and_then(|s| s.summary.cpu_time_rate())
        .unwrap();
    let (k_pct, u_pct) =
        super::cpu_kernel_user_breakdown(tot_time, state.kernel_cpu_history.latest());
    assert!((k_pct - 15.0).abs() < 1e-4);
    assert!((u_pct - 25.0).abs() < 1e-4);
    // Utility total remains preserved on cpu_history.
    assert!((state.cpu_history.latest() - 72.0).abs() < 1e-4);
    Ok(())
}

#[test]
fn cycle_overflow_disk_index_advances_and_wraps() {
    // Multi-hidden range: cycles through hidden disks [2, 3, 4] and wraps to 2.
    assert_eq!(super::cycle_overflow_disk_index(None, 2, 5), 2);
    assert_eq!(super::cycle_overflow_disk_index(Some(0), 2, 5), 2);
    assert_eq!(super::cycle_overflow_disk_index(Some(1), 2, 5), 2);
    assert_eq!(super::cycle_overflow_disk_index(Some(2), 2, 5), 3);
    assert_eq!(super::cycle_overflow_disk_index(Some(3), 2, 5), 4);
    assert_eq!(super::cycle_overflow_disk_index(Some(4), 2, 5), 2);
    // Single hidden disk: clicking when that hidden disk is active advances to 0 instead of sticking.
    assert_eq!(super::cycle_overflow_disk_index(Some(0), 1, 2), 1);
    assert_eq!(super::cycle_overflow_disk_index(Some(1), 1, 2), 0);
    // Edge cases.
    assert_eq!(super::cycle_overflow_disk_index(None, 0, 0), 0);
    assert_eq!(super::cycle_overflow_disk_index(Some(0), 0, 1), 0);
}
