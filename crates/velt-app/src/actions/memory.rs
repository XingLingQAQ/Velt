//! Application action handlers for memory cleaning, history ranges, and watch entries.
use velt_core::{
    MemoryCleanMode, MemoryCleanTargets, ONE_DAY_SECS, SEVEN_DAYS_SECS, now_unix_secs,
};
use velt_ui::{ActiveTab, HistoryViewMode, UiAction};
use windows::Win32::Foundation::HWND;

use super::DispatchFlow;
use crate::VeltApp;

fn selected_targets(
    mut targets: MemoryCleanTargets,
    action: &UiAction,
) -> Option<MemoryCleanTargets> {
    let flag = match *action {
        UiAction::ApplyMemPreset(preset) => {
            return MemoryCleanTargets::PRESETS
                .get(usize::from(preset))
                .copied();
        }
        UiAction::ToggleMemTarget(0) => &mut targets.working_sets,
        UiAction::ToggleMemTarget(1) if !targets.standby_list => &mut targets.low_priority_standby,
        UiAction::ToggleMemTarget(2) => &mut targets.standby_list,
        UiAction::ToggleMemTarget(3) => &mut targets.system_file_cache,
        UiAction::ToggleMemTarget(4) => &mut targets.modified_page_list,
        UiAction::ToggleMemTarget(5) => &mut targets.combine_pages,
        _ => return None,
    };
    *flag = !*flag;
    Some(targets)
}

pub(crate) fn handle(app: &mut VeltApp, hwnd: HWND, action: &UiAction) -> Option<DispatchFlow> {
    if let UiAction::StopWatchProgram(key) = action {
        if app.state.process_watch.stop_watch_by_key(key) {
            app.save_process_watch();
            if let Some(ui) = &mut app.ui {
                ui.show_toast(velt_core::i18n::strings().app.watch_stopped_process);
            }
        }
        return Some(DispatchFlow::Continue);
    }
    if let UiAction::RemoveWatchProgram(key) = action {
        if app.state.process_watch.remove_program_by_key(key) {
            app.save_process_watch();
            if let Some(ui) = &mut app.ui {
                ui.watch_selected_prog = 0;
                ui.watch_selected_run = 0;
                ui.watch_compare_run = None;
                ui.show_toast(velt_core::i18n::strings().app.watch_removed_record);
            }
        }
        return Some(DispatchFlow::Continue);
    }
    match *action {
        UiAction::ToggleMemTarget(_) | UiAction::ApplyMemPreset(_) => {
            let mut st = app.pill_shared.borrow_mut();
            let previous = st.settings.mem_clean_targets;
            let Some(targets) = selected_targets(previous, action) else {
                return Some(DispatchFlow::Continue);
            };
            // No target means the schedule is paused. Resume with a full interval,
            // never immediately clean the first box the user checks after a pause.
            if previous.is_empty()
                && !targets.is_empty()
                && st.settings.auto_clean_interval_mins.is_some()
            {
                app.last_interval_clean = Some(std::time::Instant::now());
            }
            st.settings.mem_clean_targets = targets;
            st.save_settings();
            if let Some(ui) = &mut app.ui {
                ui.mem_targets = targets;
            }
        }
        UiAction::OpenMemoryCleanerTab => {
            app.select_tab(ActiveTab::MemoryCleaner);
        }
        UiAction::CleanMemoryCustom => {
            if let Some(targets) = app.ui.as_ref().map(|u| u.mem_targets) {
                app.run_memory_clean_targets(targets);
                app.ensure_animating(hwnd);
            }
        }
        UiAction::SetMemoryCleanMode(deep) => {
            if let Some(ui) = &mut app.ui {
                ui.mem_clean_deep = deep;
            }
            app.ensure_animating(hwnd);
        }
        UiAction::CleanSystemMemory => {
            let deep = app.ui.as_ref().is_some_and(|u| u.mem_clean_deep);
            let mode = if deep {
                MemoryCleanMode::Deep
            } else {
                MemoryCleanMode::Gentle
            };
            app.run_memory_clean(mode);
            app.ensure_animating(hwnd);
        }
        UiAction::SetAutoCleanThreshold(val) => {
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.auto_clean_mem_threshold = val;
                st.save_settings();
            }
            if let Some(ui) = &mut app.ui {
                ui.auto_clean_mem_threshold = val;
                let s = &velt_core::i18n::strings().app;
                ui.show_toast(match val {
                    Some(t) => super::fmt_u64(
                        s.auto_clean_threshold_on_prefix,
                        t as u64,
                        s.auto_clean_threshold_on_suffix,
                    ),
                    None => s.auto_clean_threshold_off.to_owned(),
                });
            }
        }
        UiAction::SetAutoCleanInterval(mins) => {
            {
                let mut st = app.pill_shared.borrow_mut();
                st.settings.auto_clean_interval_mins = mins;
                st.save_settings();
            }
            app.last_interval_clean = mins.map(|_| std::time::Instant::now());
            if let Some(ui) = &mut app.ui {
                ui.auto_clean_interval_mins = mins;
                let s = &velt_core::i18n::strings().app;
                ui.show_toast(match mins {
                    Some(m) => super::fmt_u64(
                        s.auto_clean_interval_on_prefix,
                        m as u64,
                        s.auto_clean_interval_on_suffix,
                    ),
                    None => s.auto_clean_interval_off.to_owned(),
                });
            }
        }
        UiAction::SetHistoryMetric(metric) => {
            if let Some(ui) = &mut app.ui {
                ui.history_metric = metric;
                ui.history_pinned_idx = None;
            }
            app.ensure_animating(hwnd);
        }
        UiAction::SetHistoryWindow7d(is_7d) => {
            if let Some(ui) = &mut app.ui {
                ui.history_window_7d = is_7d;
                ui.set_history_zoom(None);
            }
            app.ensure_animating(hwnd);
        }
        UiAction::SetHistoryViewMode(mode) => {
            if let Some(ui) = &mut app.ui {
                ui.history_view_mode = mode;
                ui.reset_scroll();
            }
            app.ensure_animating(hwnd);
        }
        UiAction::ResetHistoryZoom => {
            if let Some(ui) = &mut app.ui {
                ui.set_history_zoom(None);
            }
            app.ensure_animating(hwnd);
        }
        UiAction::JumpToHistoryRange(start, end) => {
            if let Some(ui) = &mut app.ui {
                let now = now_unix_secs();
                if start < now.saturating_sub(ONE_DAY_SECS) {
                    ui.history_window_7d = true;
                }
                ui.history_view_mode = HistoryViewMode::System;
                ui.set_history_zoom(Some((start, end)));
            }
            app.ensure_animating(hwnd);
        }
        UiAction::SelectWatchProgram(idx) => {
            if let Some(ui) = &mut app.ui {
                ui.watch_selected_prog = idx;
                ui.watch_selected_run = 0;
                ui.watch_compare_run = None;
                ui.reset_scroll();
            }
            app.ensure_animating(hwnd);
        }
        UiAction::SelectWatchRun(idx) => {
            if let Some(ui) = &mut app.ui {
                ui.watch_selected_run = idx;
                if ui.watch_compare_run == Some(idx) {
                    ui.watch_compare_run = None;
                }
            }
            app.ensure_animating(hwnd);
        }
        UiAction::SelectWatchCompareRun(opt) => {
            if let Some(ui) = &mut app.ui {
                ui.watch_compare_run = opt;
            }
            app.ensure_animating(hwnd);
        }
        UiAction::SetWatchMetric(m) => {
            if let Some(ui) = &mut app.ui {
                ui.watch_metric = m;
            }
            app.ensure_animating(hwnd);
        }
        UiAction::TogglePinHistoryPoint => {
            if let Some(ui) = &mut app.ui {
                let now = now_unix_secs();
                let cutoff = now.saturating_sub(if ui.history_window_7d {
                    SEVEN_DAYS_SECS
                } else {
                    ONE_DAY_SECS
                });
                let cnt = ui
                    .history_points
                    .iter()
                    .filter(|p| p.timestamp_secs >= cutoff)
                    .count();
                if cnt > 0 {
                    if ui.history_pinned_idx.is_some() {
                        ui.history_pinned_idx = None;
                    } else {
                        let idx = ui.history_hover_idx.unwrap_or(cnt - 1).min(cnt - 1);
                        ui.history_pinned_idx = Some(idx);
                    }
                }
            }
        }
        _ => return None,
    }
    Some(DispatchFlow::Continue)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restoring_empty_schedule_waits_for_a_new_interval() {
        // No window, worker or settings directory: only exercise action dispatch.
        let mut app = VeltApp::new_with_data_dir(None, None, None, None);
        let old = std::time::Instant::now() - std::time::Duration::from_secs(3601);
        app.last_interval_clean = Some(old);
        {
            let mut st = app.pill_shared.borrow_mut();
            st.settings.auto_clean_interval_mins = Some(60);
            st.settings.mem_clean_targets = MemoryCleanTargets::PRESETS[2];
        }
        handle(&mut app, HWND::default(), &UiAction::ToggleMemTarget(0));
        assert!(
            app.pill_shared
                .borrow()
                .settings
                .mem_clean_targets
                .is_empty()
        );
        let resumed = std::time::Instant::now();
        handle(&mut app, HWND::default(), &UiAction::ApplyMemPreset(0));
        let start = app.last_interval_clean.unwrap();
        assert!(start >= resumed);
        handle(&mut app, HWND::default(), &UiAction::ToggleMemTarget(3));
        assert_eq!(app.last_interval_clean, Some(start));
        assert!(app.pending_clean.lock().unwrap().is_empty());
    }

    #[test]
    fn memory_commands_select_exact_targets_without_running_cleanup() {
        let gentle = MemoryCleanTargets::gentle();
        let select = |i| selected_targets(gentle, &UiAction::ApplyMemPreset(i));
        assert_eq!(select(0), Some(gentle));
        assert_eq!(select(1), Some(MemoryCleanTargets::deep()));
        let ws = select(2).unwrap();
        assert!(
            ws.working_sets
                && MemoryCleanTargets {
                    working_sets: false,
                    ..ws
                }
                .is_empty()
        );
        assert_eq!(select(3), None);
        let toggle = |targets, i| selected_targets(targets, &UiAction::ToggleMemTarget(i));
        let full = toggle(gentle, 2).unwrap();
        assert!(full.standby_list && full.low_priority_standby);
        assert_eq!(toggle(full, 1), None);
        assert_eq!(toggle(full, 2), Some(gentle));
        assert_eq!(toggle(gentle, 6), None);
        assert!(toggle(ws, 0).unwrap().is_empty());
        assert!(toggle(gentle, 3).unwrap().system_file_cache);
        assert!(toggle(gentle, 4).unwrap().modified_page_list);
        assert!(!toggle(gentle, 5).unwrap().combine_pages);
    }
}
