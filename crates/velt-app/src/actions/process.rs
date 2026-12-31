//! Application action handlers for process details, priorities, termination, and inspector panels.
use velt_core::{
    attach_debugger_for_instance, center_process_window, compute_file_sha256,
    default_minidump_path, empty_working_set_for_instance, inspect_process,
    inspect_process_for_instance, now_unix_secs, resume_thread, run_new_task,
    set_efficiency_mode_for_instance, set_process_affinity_for_instance,
    set_process_io_priority_for_instance, set_process_memory_priority_for_instance,
    set_process_priority_for_instance, suspend_thread, terminate_process_tree,
    toggle_window_topmost, virustotal_file_url, write_minidump_for_instance,
};
use velt_ui::{AffinityPreset, UiAction};
use windows::Win32::Foundation::HWND;

use super::{DispatchFlow, fmt_err};
use crate::{VeltApp, open_file_location, resolve_process_path};

/// Build a read-only confirmation from the displayed snapshot. The first
/// request and the final click must resolve to the same process instances
/// and listening endpoints. An unknown creation time cannot be confirmed.
fn preview(
    app: &VeltApp,
    pid: u32,
    created: i64,
    tree: bool,
    source_port: Option<std::sync::Arc<velt_ui::PortKey>>,
) -> Option<velt_ui::ProcessEndPreview> {
    let snapshot = app.state.latest.as_ref()?;
    if pid <= 4 || created <= 0 || !app.state.is_process_live((pid, created)) {
        return None;
    }
    let root = snapshot
        .processes
        .iter()
        .find(|p| (p.pid, p.create_time) == (pid, created))?;
    if source_port
        .as_ref()
        .is_some_and(|key| key.pid != pid || !snapshot.ports.iter().any(|port| key.matches(port)))
    {
        return None;
    }
    let mut members = vec![(pid, created)];
    let mut ids = std::collections::HashSet::from([pid]);
    if tree {
        let mut children = std::collections::HashMap::<u32, Vec<_>>::new();
        for sample in &snapshot.processes {
            children.entry(sample.ppid).or_default().push(sample);
        }
        let mut index = 0;
        while let Some(&(parent, born)) = members.get(index) {
            index += 1;
            for child in children.remove(&parent).into_iter().flatten() {
                if child.pid <= 4 || child.create_time < born || !ids.insert(child.pid) {
                    return None;
                }
                members.push((child.pid, child.create_time));
            }
        }
        members.sort_unstable();
    }
    let mut ports: Vec<_> = snapshot
        .ports
        .iter()
        .filter(|p| ids.contains(&p.pid))
        .map(velt_ui::PortKey::from_port)
        .collect();
    ports.sort_by(|a, b| {
        (a.pid, a.local_port, &a.local_addr).cmp(&(b.pid, b.local_port, &b.local_addr))
    });
    Some(velt_ui::ProcessEndPreview {
        root: (pid, created),
        name: root.name.clone(),
        tree,
        members,
        ports,
        source_port,
    })
}

pub(super) fn request_end(
    app: &mut VeltApp,
    pid: u32,
    created: i64,
    tree: bool,
    source_port: Option<std::sync::Arc<velt_ui::PortKey>>,
) {
    let request = preview(app, pid, created, tree, source_port);
    if let Some(ui) = &mut app.ui {
        if let Some(request) = request {
            ui.open_process_end_confirm(request);
        } else {
            ui.show_toast(velt_core::i18n::strings().app.process_scope_changed);
        }
    }
}

#[cfg(feature = "theme-neutral")]
fn neutral_batch_preview(app: &VeltApp) -> Option<Vec<velt_ui::BatchProcessTarget>> {
    let checked = app.ui.as_ref()?.neutral_checked();
    if checked.is_empty() {
        return None;
    }
    let snapshot = app.state.latest.as_ref()?;
    let mut targets = Vec::with_capacity(checked.len());
    for sample in &snapshot.processes {
        let identity = (sample.pid, sample.create_time);
        if checked.binary_search(&identity).is_ok() {
            if !app.state.is_process_live(identity) {
                return None;
            }
            targets.push(velt_ui::BatchProcessTarget {
                identity,
                name: sample.name.clone(),
            });
        }
    }
    if targets.len() != checked.len() {
        return None;
    }
    targets.sort_unstable_by_key(|target| target.identity);
    Some(targets)
}

#[cfg(feature = "theme-neutral")]
fn refresh_neutral_batch_preview(app: &mut VeltApp) -> Option<Vec<velt_ui::BatchProcessTarget>> {
    let ui = app.ui.as_mut()?;
    let checked = ui.neutral_checked().len();
    if checked == 0 {
        return None;
    }
    ui.refresh_neutral_batch_scope(&app.state);
    let preview = neutral_batch_preview(app).filter(|targets| targets.len() == checked);
    if preview.is_none()
        && let Some(ui) = &mut app.ui
    {
        ui.show_toast(velt_core::i18n::strings().app.process_scope_changed);
    }
    preview
}

#[cfg(feature = "theme-neutral")]
fn run_neutral_batch(
    app: &mut VeltApp,
    targets: std::sync::Arc<[velt_ui::BatchProcessTarget]>,
    efficiency: bool,
) {
    // One user request consumes one queue slot, even with hundreds of rows.
    if app.run_task(move || {
        let mut done = 0;
        for target in targets.iter() {
            let (pid, created) = target.identity;
            let result = if efficiency {
                set_efficiency_mode_for_instance(pid, Some(created), true)
            } else {
                velt_core::terminate_process_for_instance(pid, Some(created))
            };
            done += usize::from(result.is_ok());
        }
        let total = targets.len();
        match (efficiency, velt_core::i18n::is_en()) {
            (true, true) => format!("Efficiency mode enabled for {done} of {total} processes."),
            (true, false) => format!("已为 {done} / {total} 个进程启用效率模式。"),
            (false, true) => format!("Ended {done} of {total} processes."),
            (false, false) => format!("已结束 {done} / {total} 个进程。"),
        }
    }) && let Some(ui) = &mut app.ui
    {
        ui.neutral_clear_checked();
    }
}

#[inline(never)]
fn kill_tree_task(app: &mut VeltApp, pid: u32, snap: std::sync::Arc<velt_core::SystemSnapshot>) {
    app.run_task(move || {
        let s = velt_core::i18n::strings();
        match terminate_process_tree(pid, &snap.processes) {
            Ok(n) => super::fmt_u64(
                s.app.proc_tree_terminated_prefix,
                n as u64,
                s.app.proc_tree_terminated_suffix,
            ),
            Err(e) => fmt_err(s.errors.terminate_tree_failed, &e),
        }
    });
}

#[inline(never)]
fn set_io_priority(app: &mut VeltApp, pid: u32, created: i64, io: velt_core::IoPriority) {
    let s = velt_core::i18n::strings();
    let res = set_process_io_priority_for_instance(pid, Some(created), io);
    toast_result(
        app,
        res,
        true,
        super::concat_str(
            &super::fmt_u64(
                s.app.proc_io_prio_set_prefix,
                pid as u64,
                s.app.proc_io_prio_set_mid,
            ),
            io.label(),
            "",
        ),
        s.errors.set_io_prio_failed,
    );
}

#[inline(never)]
fn set_memory_priority(app: &mut VeltApp, pid: u32, created: i64, level: u32) {
    let s = velt_core::i18n::strings();
    let res = set_process_memory_priority_for_instance(pid, Some(created), level);
    toast_result(
        app,
        res,
        true,
        super::fmt_u64(
            &super::fmt_u64(
                s.app.proc_mem_prio_set_prefix,
                pid as u64,
                s.app.proc_mem_prio_set_mid,
            ),
            level as u64,
            "",
        ),
        s.errors.set_mem_prio_failed,
    );
}

#[inline(never)]
fn toast_result(
    app: &mut VeltApp,
    res: Result<(), velt_core::CoreError>,
    refresh_detail: bool,
    ok_msg: String,
    err_prefix: &str,
) {
    let msg = match res {
        Ok(()) => {
            if refresh_detail {
                app.detail_request = None;
                app.refresh_selected_detail();
            }
            ok_msg
        }
        Err(e) => fmt_err(err_prefix, &e),
    };
    if let Some(ui) = &mut app.ui {
        ui.show_toast(msg);
    }
}

pub(crate) fn handle(app: &mut VeltApp, hwnd: HWND, action: &UiAction) -> Option<DispatchFlow> {
    match *action {
        UiAction::SelectProcess(pid, create_time) => {
            app.state.select_process_instance(pid, create_time);
            if let Some(ui) = &mut app.ui {
                ui.reset_drawer_scroll();
            }
            app.refresh_selected_detail();
        }
        UiAction::ToggleWatchProcessPid(pid, created) => {
            if created <= 0 || !app.state.is_process_live((pid, created)) {
                if let Some(ui) = &mut app.ui {
                    ui.show_toast(velt_core::i18n::strings().app.watch_target_instance_changed);
                }
                return Some(DispatchFlow::Continue);
            }
            let target = app
                .state
                .latest
                .as_ref()
                .and_then(|s| {
                    s.processes
                        .iter()
                        .find(|p| (p.pid, p.create_time) == (pid, created))
                })
                .cloned();
            if let Some(proc_item) = target {
                let watching = app.state.process_watch.toggle_watch_with_summary(
                    &proc_item.exe_path,
                    &proc_item.name,
                    Some(&proc_item),
                    app.state.latest.as_ref().map(|s| &s.summary),
                    now_unix_secs(),
                );
                app.save_process_watch();
                if let Some(ui) = &mut app.ui {
                    let s = velt_core::i18n::strings();
                    ui.show_toast(match watching {
                        Ok(_) if app.state.process_watch.load_issue().is_some() => {
                            s.app.watch_file_temp_only.to_owned()
                        }
                        Ok(true) if proc_item.exe_path.is_empty() => {
                            s.app.watch_locked_waiting_path.to_owned()
                        }
                        Ok(true) => {
                            super::concat_str(s.app.watch_started_prefix, &proc_item.name, "")
                        }
                        Ok(false) => {
                            super::concat_str(s.app.watch_stopped_prefix, &proc_item.name, "")
                        }
                        Err(_) => s.app.watch_max_programs_reached.to_owned(),
                    });
                }
            }
        }
        UiAction::ToggleExpandPid(pid) => {
            if let Some(ui) = &mut app.ui {
                ui.trigger_proc_group_expand(pid);
            }
            if app.state.mode == velt_state::ViewMode::Pro && app.state.tree_view {
                app.state.toggle_tree_node(pid);
            } else if let Some(group_key) = app
                .state
                .latest
                .as_ref()
                .and_then(|s| s.processes.iter().find(|p| p.pid == pid))
                .map(|p| p.group_key())
            {
                app.state.toggle_group_expanded(&group_key);
            }
            app.ensure_animating(hwnd);
        }
        UiAction::SetDrawerTab(dt) => {
            app.state.drawer_tab = dt;
            if let Some(ui) = &mut app.ui {
                ui.reset_drawer_scroll();
            }
            app.refresh_selected_detail();
        }
        UiAction::SuspendThread(tid) => {
            let s = velt_core::i18n::strings();
            let msg = match suspend_thread(tid) {
                Ok(()) => super::fmt_u64(s.app.thread_suspended_prefix, tid as u64, ""),
                Err(e) => super::fmt_err(s.errors.suspend_thread_failed, &e),
            };
            if let Some(ui) = &mut app.ui {
                ui.show_toast(msg);
            }
            app.refresh_selected_detail();
        }
        UiAction::ResumeThread(tid) => {
            let s = velt_core::i18n::strings();
            let msg = match resume_thread(tid) {
                Ok(()) => super::fmt_u64(s.app.thread_resumed_prefix, tid as u64, ""),
                Err(e) => super::fmt_err(s.errors.resume_thread_failed, &e),
            };
            if let Some(ui) = &mut app.ui {
                ui.show_toast(msg);
            }
            app.refresh_selected_detail();
        }
        UiAction::ToggleSuspendSelected => {
            if let Some((pid, created)) = app.state.selected_process {
                app.toggle_suspend_pid(pid, created);
            }
        }
        UiAction::ToggleSuspendPid(pid, created) => {
            app.toggle_suspend_pid(pid, created);
        }
        UiAction::OpenSelectedLocation => {
            if let Some(pid) = app.state.selected_pid() {
                let path = app.process_exe_path(pid);
                app.run_task(move || {
                    let path = resolve_process_path(pid, path);
                    let ok = open_file_location(&path);
                    let s = velt_core::i18n::strings();
                    (if ok {
                        s.common.located_in_explorer
                    } else {
                        s.app.open_proc_dir_failed
                    })
                    .to_owned()
                });
            }
        }
        UiAction::OpenProcessLocationPid(pid) => {
            let path = app.process_exe_path(pid);
            app.run_task(move || {
                let path = resolve_process_path(pid, path);
                let ok = open_file_location(&path);
                let s = velt_core::i18n::strings();
                (if ok {
                    s.common.located_in_explorer
                } else {
                    s.app.open_proc_dir_failed
                })
                .to_owned()
            });
        }
        UiAction::CopyProcessPathPid(pid) => {
            let path = app.process_exe_path(pid);
            if path.is_empty() {
                let ticket = app.begin_copy();
                if let Some(worker) = &app.copy_path_worker {
                    worker.request((ticket, pid));
                } else if let Some(ui) = &mut app.ui {
                    ui.show_toast(velt_core::i18n::strings().app.path_query_start_failed);
                }
            } else {
                let ok = app.write_input_clipboard(hwnd, &path);
                if let Some(ui) = &mut app.ui {
                    let s = velt_core::i18n::strings();
                    ui.show_toast(if ok {
                        s.app.copied_process_path
                    } else {
                        s.common.copy_failed
                    });
                }
            }
        }
        UiAction::CopyProcessSha256Pid(pid) => {
            let path = app.process_exe_path(pid);
            let ticket = app.begin_copy();
            let clip_slot = app.pending_clipboard.clone();
            app.run_task(move || {
                let s = velt_core::i18n::strings();
                let resolved = if !path.is_empty() {
                    path
                } else {
                    inspect_process(pid).map(|d| d.exe_path).unwrap_or_default()
                };
                if resolved.is_empty() {
                    return s.app.exe_path_unavailable.to_owned();
                }
                match compute_file_sha256(&resolved) {
                    Ok(sha256) => {
                        clip_slot
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .finish(ticket, sha256);
                        // The UI reports success only after the clipboard accepts the data.
                        String::new()
                    }
                    Err(e) => super::fmt_err(s.errors.sha256_failed, &e),
                }
            });
        }
        UiAction::LookupProcessFileHashPid(pid) => {
            let path = app.process_exe_path(pid);
            app.run_task(move || {
                let s = velt_core::i18n::strings();
                let resolved = if !path.is_empty() {
                    path
                } else {
                    inspect_process(pid).map(|d| d.exe_path).unwrap_or_default()
                };
                if resolved.is_empty() {
                    return s.app.exe_path_unavailable.to_owned();
                }
                match compute_file_sha256(&resolved) {
                    Ok(sha256) => {
                        let url = virustotal_file_url(&sha256);
                        match run_new_task(&url, false) {
                            Ok(()) => s.app.hash_lookup_opened.to_owned(),
                            Err(e) => super::fmt_err(s.errors.open_browser_failed, &e),
                        }
                    }
                    Err(e) => super::fmt_err(s.errors.sha256_failed, &e),
                }
            });
        }
        UiAction::CopyProcessPid(pid) => {
            let ok = app.write_input_clipboard(hwnd, &pid.to_string());
            if let Some(ui) = &mut app.ui {
                let s = velt_core::i18n::strings();
                ui.show_toast(if ok {
                    super::fmt_u64(s.app.copied_pid_prefix, pid as u64, "")
                } else {
                    s.common.copy_failed.to_owned()
                });
            }
        }
        UiAction::SetEfficiencyModePid(pid, created, enabled) => {
            app.run_task(move || {
                let s = velt_core::i18n::strings();
                match set_efficiency_mode_for_instance(pid, Some(created), enabled) {
                    Ok(()) => super::fmt_u64(
                        "PID ",
                        pid as u64,
                        if enabled {
                            s.app.eco_mode_enabled_suffix
                        } else {
                            s.app.eco_mode_disabled_suffix
                        },
                    ),
                    Err(e) => super::fmt_err(s.errors.set_eco_mode_failed, &e),
                }
            });
        }
        #[cfg(feature = "theme-neutral")]
        UiAction::NeutralToggleChecked(pid, created) => {
            if let Some(ui) = &mut app.ui {
                ui.neutral_toggle_checked(&app.state, (pid, created));
            }
        }
        #[cfg(feature = "theme-neutral")]
        UiAction::NeutralSetAllChecked(all) => {
            if let Some(ui) = &mut app.ui {
                ui.neutral_select_all(&app.state, all);
            }
        }
        #[cfg(feature = "theme-neutral")]
        UiAction::NeutralClearChecked => {
            if let Some(ui) = &mut app.ui {
                ui.neutral_clear_checked();
            }
        }
        #[cfg(feature = "theme-neutral")]
        UiAction::NeutralBatchEfficiency => {
            let Some(list) = refresh_neutral_batch_preview(app) else {
                return Some(DispatchFlow::Continue);
            };
            let list: Vec<_> = list
                .into_iter()
                .filter(|target| {
                    app.state.latest.as_ref().is_some_and(|s| {
                        s.processes.iter().any(|p| {
                            (p.pid, p.create_time) == target.identity && !p.is_efficiency_mode
                        })
                    })
                })
                .collect();
            if list.is_empty() {
                if let Some(ui) = &mut app.ui {
                    ui.show_toast(if velt_core::i18n::is_en() {
                        "Efficiency mode is already on for the selected processes."
                    } else {
                        "选中的进程已启用效率模式。"
                    });
                }
            } else {
                run_neutral_batch(app, list.into(), true);
            }
        }
        #[cfg(feature = "theme-neutral")]
        UiAction::NeutralBatchEnd => {
            if let Some(list) = refresh_neutral_batch_preview(app)
                && let Some(ui) = &mut app.ui
            {
                ui.open_batch_process_confirm(list);
            }
        }
        #[cfg(feature = "theme-neutral")]
        UiAction::ConfirmNeutralBatchEnd(ref expected) => {
            if !app
                .ui
                .as_mut()
                .is_some_and(|ui| ui.take_delete_confirmation(action))
            {
                return Some(DispatchFlow::Continue);
            }
            if let Some(ui) = &mut app.ui {
                ui.refresh_neutral_batch_scope(&app.state);
            }
            if neutral_batch_preview(app).as_deref() == Some(expected.as_ref()) {
                run_neutral_batch(app, expected.clone(), false);
            } else if let Some(ui) = &mut app.ui {
                ui.show_toast(velt_core::i18n::strings().app.scope_changed_cancelled);
            }
        }
        #[cfg(feature = "theme-neutral")]
        UiAction::NeutralToggleColumn(bit) => {
            if let Some(ui) = &mut app.ui {
                ui.neutral_toggle_column(bit);
            }
        }
        #[cfg(feature = "theme-neutral")]
        UiAction::NeutralOpenColumnsMenu => {
            if let Some(ui) = &mut app.ui {
                ui.open_neutral_columns_menu(app.state.mode);
            }
        }
        UiAction::NeutralBackToLive => {
            app.state.set_ctrl_frozen(false);
        }
        UiAction::NeutralClearFilters => {
            app.state.search_query.clear();
            app.state.filter = velt_state::ProcessFilter::All;
            app.state.leak_filter_only = false;
            app.clear_selection_if_hidden();
            if let Some(ui) = &mut app.ui {
                ui.reset_scroll();
            }
        }
        UiAction::EmptyWorkingSetPid(pid, created) => {
            app.run_task(move || {
                let s = velt_core::i18n::strings();
                match empty_working_set_for_instance(pid, Some(created)) {
                    Ok(()) => velt_core::i18n::fmt1(s.app.trimmed_pid_ws_fmt, &pid),
                    Err(e) => super::fmt_err(s.errors.trim_ws_failed, &e),
                }
            });
        }
        UiAction::WriteMinidumpPid(pid, created) => {
            let name = app
                .state
                .latest
                .as_ref()
                .and_then(|s| {
                    s.processes
                        .iter()
                        .find(|p| p.pid == pid && p.create_time == created)
                })
                .map(|p| p.name.clone())
                .unwrap_or_else(|| "process".to_owned());
            if let Some(ui) = &mut app.ui {
                let s = velt_core::i18n::strings();
                ui.show_toast(super::fmt_u64(
                    s.app.minidump_creating_prefix,
                    pid as u64,
                    s.app.minidump_creating_suffix,
                ));
            }
            app.run_task(move || {
                let s = velt_core::i18n::strings();
                let path = default_minidump_path(&name, pid);
                match write_minidump_for_instance(pid, Some(created), &path) {
                    Ok(()) => super::concat_str(
                        s.app.minidump_created_prefix,
                        &path.to_string_lossy(),
                        "",
                    ),
                    Err(e) => super::fmt_err(s.errors.create_dump_failed, &e),
                }
            });
        }
        UiAction::AnalyzeWaitChain(key) => {
            if app.state.contains_process_instance(key)
                && let Some(worker) = &app.wait_worker
            {
                app.state
                    .select_process_instance(key.pid, key.create_time as i64);
                worker.request(key);
                if let Some(ui) = &mut app.ui {
                    ui.show_toast(velt_core::i18n::strings().app.wait_chain_analyzing);
                }
            }
        }
        UiAction::RevealAnomaly(key) => {
            if app.state.reveal_anomaly(key) {
                app.select_tab(velt_ui::ActiveTab::Processes);
                if let Some(ui) = &mut app.ui {
                    ui.drawer_open = true;
                    ui.reset_drawer_scroll();
                    ui.scroll_to_pid(&app.state, key.pid);
                    ui.dismiss_anomaly_notifications(key);
                }
                app.refresh_selected_detail();
            } else if let Some(ui) = &mut app.ui {
                ui.show_toast(velt_core::i18n::strings().app.process_already_exited);
            }
        }
        UiAction::MuteAnomaly(key) => {
            app.state.leak_detector.mute_instance(key);
            app.state.view_rev = app.state.view_rev.wrapping_add(1);
            if let Some(ui) = &mut app.ui {
                ui.dismiss_anomaly_notifications(key);
                ui.show_toast(velt_core::i18n::strings().app.anomaly_muted_session);
            }
        }
        UiAction::EndSelected | UiAction::EndTreeSelected => {
            if let Some((pid, created)) = app.state.selected_process {
                if app.is_pid_visible(pid) {
                    request_end(
                        app,
                        pid,
                        created,
                        matches!(action, UiAction::EndTreeSelected),
                        None,
                    );
                } else {
                    app.clear_selection_if_hidden();
                }
            }
        }
        UiAction::EndProcessPid(pid, created) | UiAction::KillProcessTreePid(pid, created) => {
            request_end(
                app,
                pid,
                created,
                matches!(action, UiAction::KillProcessTreePid(..)),
                None,
            );
        }
        UiAction::ConfirmEndProcess(ref expected) => {
            let (pid, created) = expected.root;
            if !app
                .ui
                .as_mut()
                .is_some_and(|ui| ui.take_delete_confirmation(action))
            {
                return Some(DispatchFlow::Continue);
            }
            if preview(
                app,
                pid,
                created,
                expected.tree,
                expected.source_port.clone(),
            )
            .as_ref()
                != Some(expected.as_ref())
            {
                if let Some(ui) = &mut app.ui {
                    ui.show_toast(velt_core::i18n::strings().app.scope_changed_cancelled);
                }
            } else if expected.tree {
                if let Some(snapshot) = app.state.latest.clone() {
                    kill_tree_task(app, pid, snapshot);
                }
            } else {
                app.terminate_pid_with_toast(pid, created);
            }
        }
        UiAction::JumpToPpid(ppid) => {
            if app.state.reveal_process(ppid) {
                if let Some(ui) = &mut app.ui {
                    ui.scroll_to_pid(&app.state, ppid);
                }
                app.refresh_selected_detail();
            } else if let Some(ui) = &mut app.ui {
                let s = velt_core::i18n::strings();
                ui.show_toast(super::fmt_u64(
                    s.app.parent_pid_exited_prefix,
                    ppid as u64,
                    s.app.parent_pid_exited_suffix,
                ));
            }
        }
        UiAction::SetPrioritySelected(class) => {
            if let Some((pid, created)) = app.state.selected_process {
                let s = velt_core::i18n::strings();
                let res = set_process_priority_for_instance(pid, Some(created), class);
                toast_result(
                    app,
                    res,
                    true,
                    velt_core::i18n::fmt1(s.app.priority_updated_fmt, &pid),
                    s.errors.set_priority_failed,
                );
            }
        }
        UiAction::SetProcessPriorityPid(pid, created, class) => {
            let s = velt_core::i18n::strings();
            let res = set_process_priority_for_instance(pid, Some(created), class);
            let refresh = app.state.selected_pid() == Some(pid);
            toast_result(
                app,
                res,
                refresh,
                velt_core::i18n::fmt1(s.app.priority_updated_fmt, &pid),
                s.errors.set_priority_failed,
            );
        }
        UiAction::SetIoPrioritySelected(io) => {
            if let Some((pid, created)) = app.state.selected_process {
                set_io_priority(app, pid, created, io);
            }
        }
        UiAction::SetProcessIoPriorityPid(pid, created, io) => {
            set_io_priority(app, pid, created, io);
        }
        UiAction::SetMemoryPrioritySelected(level) => {
            if let Some((pid, created)) = app.state.selected_process {
                set_memory_priority(app, pid, created, level);
            }
        }
        UiAction::SetProcessMemoryPriorityPid(pid, created, level) => {
            set_memory_priority(app, pid, created, level);
        }
        UiAction::AttachDebuggerPid(pid, created) => {
            app.run_task(move || {
                let s = velt_core::i18n::strings();
                match attach_debugger_for_instance(pid, Some(created)) {
                    Ok(()) => super::fmt_u64(s.app.debugger_attached_prefix, pid as u64, ""),
                    Err(velt_core::CoreError::NotFound) => {
                        s.app.debugger_not_configured_or_exited.to_owned()
                    }
                    Err(e) => super::fmt_err(s.errors.attach_debugger_failed, &e),
                }
            });
        }
        UiAction::ToggleCoreAffinity(core_idx) => {
            if let Some((pid, created)) = app.state.selected_process {
                let cur_mask = app
                    .ui
                    .as_ref()
                    .and_then(|u| u.selected_detail.as_ref())
                    .filter(|d| d.pid == pid)
                    .map(|d| d.affinity_mask)
                    .unwrap_or(0);
                let new_mask = cur_mask ^ (1usize << core_idx);
                let s = velt_core::i18n::strings();
                let msg = if new_mask == 0 {
                    s.app.affinity_keep_one_core.to_string()
                } else {
                    match set_process_affinity_for_instance(pid, Some(created), new_mask) {
                        Ok(()) => {
                            app.detail_request = None;
                            app.refresh_selected_detail();
                            velt_core::i18n::fmt1(s.app.affinity_updated_fmt, &pid)
                        }
                        Err(e) => super::fmt_err(s.errors.set_affinity_failed, &e),
                    }
                };
                if let Some(ui) = &mut app.ui {
                    ui.show_toast(msg);
                }
            }
        }
        UiAction::SetAffinityPreset(preset) => {
            if let Some((pid, created)) = app.state.selected_process {
                let sys_mask = app
                    .ui
                    .as_ref()
                    .and_then(|u| u.selected_detail.as_ref())
                    .filter(|d| d.pid == pid)
                    .map(|d| d.system_affinity_mask)
                    .unwrap_or(0);
                let target_mask = match preset {
                    AffinityPreset::All => sys_mask,
                    AffinityPreset::PCores => sys_mask & 0x0F,
                    AffinityPreset::ECores => sys_mask & !0x0F,
                };
                let target_mask = if target_mask == 0 {
                    sys_mask
                } else {
                    target_mask
                };
                if target_mask != 0 {
                    let s = velt_core::i18n::strings();
                    let msg =
                        match set_process_affinity_for_instance(pid, Some(created), target_mask) {
                            Ok(()) => {
                                app.detail_request = None;
                                app.refresh_selected_detail();
                                velt_core::i18n::fmt1(s.app.affinity_preset_applied_fmt, &pid)
                            }
                            Err(e) => super::fmt_err(s.errors.set_affinity_failed, &e),
                        };
                    if let Some(ui) = &mut app.ui {
                        ui.show_toast(msg);
                    }
                }
            }
        }
        UiAction::CopyInspectorPath(pid, created)
        | UiAction::CopyWorkingDirectory(pid, created) => {
            let identity = (pid, created);
            if app.state.selected_process != Some(identity)
                || app.state.drawer_tab != velt_state::DrawerTab::Overview
                || !app.state.is_process_live(identity)
                || !app.ui.as_ref().is_some_and(|ui| {
                    ui.drawer_open && ui.active_tab == velt_ui::ActiveTab::Processes
                })
            {
                return Some(DispatchFlow::Continue);
            }
            // Never substitute the command line or resolve a recycled PID asynchronously.
            let s = velt_core::i18n::strings();
            let (path, success) = if matches!(action, UiAction::CopyWorkingDirectory(..)) {
                let key = velt_core::ProcessKey::new(pid, created);
                let Some(velt_core::WorkingDirectory::Path(path)) =
                    app.ui.as_ref().and_then(|ui| ui.working_directory_for(key))
                else {
                    return Some(DispatchFlow::Continue);
                };
                (path.clone(), s.app.copied_working_directory)
            } else {
                (app.process_exe_path(pid), s.app.copied_process_path)
            };
            let msg = if path.is_empty() {
                s.app.exe_path_unavailable
            } else if app.write_input_clipboard(hwnd, &path) {
                success
            } else {
                s.common.copy_failed
            };
            if let Some(ui) = &mut app.ui {
                ui.show_toast(msg);
            }
        }
        UiAction::CopyCommandLine => {
            let text = app
                .ui
                .as_ref()
                .and_then(|u| u.selected_detail.as_ref())
                .map(|d| {
                    if !d.command_line.is_empty() {
                        d.command_line.clone()
                    } else {
                        d.exe_path.clone()
                    }
                })
                .unwrap_or_default();
            let s = velt_core::i18n::strings();
            let msg = if !text.is_empty() && app.write_input_clipboard(hwnd, &text) {
                s.app.copied_cmdline
            } else {
                s.app.no_cmdline_to_copy
            };
            if let Some(ui) = &mut app.ui {
                ui.show_toast(msg);
            }
        }
        UiAction::CopyProcessCommandLinePid(pid) => {
            let mut text = app
                .state
                .latest
                .as_ref()
                .and_then(|s| s.processes.iter().find(|p| p.pid == pid))
                .map(|p| {
                    if !p.command_line.is_empty() {
                        p.command_line.to_string()
                    } else {
                        p.exe_path.to_string()
                    }
                })
                .unwrap_or_default();
            if text.is_empty()
                && let Ok(detail) = inspect_process(pid)
            {
                text = if !detail.command_line.is_empty() {
                    detail.command_line
                } else {
                    detail.exe_path
                };
            }
            let s = velt_core::i18n::strings();
            let msg = if !text.is_empty() && app.write_input_clipboard(hwnd, &text) {
                s.app.copied_cmdline
            } else {
                s.app.no_cmdline_to_copy
            };
            if let Some(ui) = &mut app.ui {
                ui.show_toast(msg);
            }
        }
        UiAction::SetProcessAffinityPresetPid(pid, created, preset) => {
            let cached_mask = app
                .ui
                .as_ref()
                .and_then(|u| u.selected_detail.as_ref())
                .filter(|d| d.pid == pid)
                .map(|d| d.system_affinity_mask)
                .unwrap_or(0);
            app.run_task(move || {
                let s = velt_core::i18n::strings();
                let sys_mask = if cached_mask != 0 {
                    cached_mask
                } else {
                    inspect_process_for_instance(pid, Some(created))
                        .map(|d| d.system_affinity_mask)
                        .unwrap_or(0)
                };
                if sys_mask == 0 {
                    return velt_core::i18n::fmt1(s.app.affinity_mask_unavailable_fmt, &pid);
                }
                let target_mask = match preset {
                    AffinityPreset::All => sys_mask,
                    AffinityPreset::PCores => sys_mask & 0x0F,
                    AffinityPreset::ECores => sys_mask & !0x0F,
                };
                let target_mask = if target_mask == 0 {
                    sys_mask
                } else {
                    target_mask
                };
                match set_process_affinity_for_instance(pid, Some(created), target_mask) {
                    Ok(()) => velt_core::i18n::fmt1(s.app.affinity_preset_applied_fmt, &pid),
                    Err(e) => super::fmt_err(s.errors.set_affinity_failed, &e),
                }
            });
        }
        UiAction::AddProcessRulePid(pid) => {
            let proc_name = app
                .state
                .latest
                .as_ref()
                .and_then(|s| s.processes.iter().find(|p| p.pid == pid))
                .map(|p| p.name.clone())
                .unwrap_or_default();
            app.select_tab(velt_ui::ActiveTab::Settings);
            if let Some(ui) = &mut app.ui {
                let s = velt_core::i18n::strings();
                ui.reveal_process_rules();
                if !proc_name.is_empty() {
                    ui.rule_input = proc_name.clone();
                    ui.set_focused_input(velt_ui::FocusedInput::RuleInput);
                    ui.show_toast(super::concat_str(
                        s.app.rule_prefilled_prefix,
                        &proc_name,
                        s.app.rule_prefilled_suffix,
                    ));
                } else {
                    ui.show_toast(s.app.rule_fill_name_prompt);
                }
            }
        }
        UiAction::ToggleWindowTopmostPid(pid) => {
            app.run_task(move || {
                let s = velt_core::i18n::strings();
                match toggle_window_topmost(pid) {
                    Ok(true) => s.app.window_pinned.to_owned(),
                    Ok(false) => s.app.window_unpinned.to_owned(),
                    Err(e) => super::fmt_err(s.errors.pin_window_failed, &e),
                }
            });
        }
        UiAction::ToggleLeakFilter => {
            let active = app.state.toggle_leak_filter();
            if let Some(ui) = &mut app.ui {
                ui.reset_scroll();
                if active {
                    ui.show_toast(velt_core::i18n::strings().app.anomaly_filter_enabled);
                }
            }
            app.refresh_selected_detail();
        }
        UiAction::IgnoreAnomalyProgram(key) => {
            let name = app
                .state
                .latest
                .as_ref()
                .and_then(|s| {
                    s.processes
                        .iter()
                        .find(|p| velt_core::ProcessKey::from(*p) == key)
                })
                .filter(|_| app.state.contains_process_instance(key))
                .map(|p| p.name.clone());
            if let Some(name) = name {
                app.state.leak_detector.ignore_process(&name);
                app.state.view_rev = app.state.view_rev.wrapping_add(1);
                {
                    let mut st = app.pill_shared.borrow_mut();
                    if !st
                        .settings
                        .leak_ignored_processes
                        .iter()
                        .any(|n| n.eq_ignore_ascii_case(&name))
                    {
                        st.settings.leak_ignored_processes.push(name.clone());
                        st.save_settings();
                    }
                }
                if let Some(ui) = &mut app.ui {
                    if !ui
                        .leak_ignored_processes
                        .iter()
                        .any(|n| n.eq_ignore_ascii_case(&name))
                    {
                        ui.leak_ignored_processes.push(name.clone());
                    }
                    ui.sync_anomaly_notifications(&app.state.leak_detector);
                    ui.show_toast(velt_core::i18n::fmt1(
                        velt_core::i18n::strings().app.anomaly_ignored_fmt,
                        &name,
                    ));
                }
            }
        }
        UiAction::CopyProcessNamePid(pid) => {
            let name = app
                .state
                .latest
                .as_ref()
                .and_then(|s| s.processes.iter().find(|p| p.pid == pid))
                .map(|p| p.name.clone())
                .unwrap_or_default();
            let ok = !name.is_empty() && app.write_input_clipboard(hwnd, &name);
            if let Some(ui) = &mut app.ui {
                let s = velt_core::i18n::strings();
                ui.show_toast(if ok {
                    velt_core::i18n::fmt1(s.common.copy_name_fmt, &name)
                } else {
                    s.common.copy_failed.to_owned()
                });
            }
        }
        UiAction::CopyProcessRowPid(pid) => {
            let byte_unit = app.pill_shared.borrow().settings.byte_unit;
            let detail = app
                .state
                .visible_process_items()
                .into_iter()
                .find(|item| item.category_header.is_none() && item.row.pid == pid)
                .map(|item| {
                    velt_state::csv::format_process_row_detail_with_unit(&item.row, byte_unit)
                })
                .or_else(|| {
                    app.state
                        .latest
                        .as_ref()
                        .and_then(|s| {
                            s.processes
                                .iter()
                                .find(|p| p.pid == pid)
                                .map(|p| (p, &s.summary))
                        })
                        .map(|(p, summary)| {
                            velt_state::csv::format_process_row_detail_with_unit(
                                &velt_state::ProcessRow::from_snapshot(p, summary),
                                byte_unit,
                            )
                        })
                });
            let ok = detail
                .as_deref()
                .is_some_and(|text| app.write_input_clipboard(hwnd, text));
            if let Some(ui) = &mut app.ui {
                let s = velt_core::i18n::strings();
                ui.show_toast(if ok {
                    s.app.copied_process_row
                } else {
                    s.common.copy_failed
                });
            }
        }
        UiAction::CenterWindowPid(pid) => {
            app.run_task(move || {
                let s = velt_core::i18n::strings();
                match center_process_window(pid) {
                    Ok(()) => s.app.window_centered.to_owned(),
                    Err(e) => super::fmt_err(s.errors.center_window_failed, &e),
                }
            });
        }
        _ => return None,
    }
    Some(DispatchFlow::Continue)
}
