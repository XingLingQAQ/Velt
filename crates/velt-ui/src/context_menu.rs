//! Context-menu target resolution and opening for `VeltUi`.

use super::*;

impl VeltUi {
    pub(crate) fn user_session_can_manage(&self, id: u32) -> bool {
        self.sessions
            .iter()
            .any(|s| s.session_id == id && s.logon_time > 0)
    }

    /// Anchor both the row button and the keyboard menu to the same live instance.
    pub fn open_process_menu(&mut self, pid: u32, created: i64) -> bool {
        let Some(rect) = self.rclick_regions.iter().rev().find_map(|r| {
            matches!(r.target, ContextTarget::Process {pid:p,create_time:c,..} if (p,c)==(pid,created)).then_some(r.rect)
        }) else { return false; };
        let x = rect.x + rect.w - (rect.w * 0.5).min(20.0);
        let y = rect.y + rect.h * 0.5;
        if self.open_context_menu_at(x, y)
            && self.context_process_instance() == Some((pid, created))
        {
            return true;
        }
        self.close_context_menu();
        false
    }

    pub fn open_context_menu_at(&mut self, x: f32, y: f32) -> bool {
        if self.process_motion_blocks_at(x, y)
            || self.run_modal_open
            || self.overlay.details.is_some()
            || self.delete_confirm.is_some()
            || self.col_picker_open
            || self.restart_explorer_modal_open
            || self.palette_open
            || self.wait_chain_modal.is_some()
            || self.col_menu_open
            || self.close_modal_open
        {
            return false;
        }
        let matched = self
            .rclick_regions
            .iter()
            .rev()
            .find(|r| r.rect.contains(x, y))
            .map(|r| {
                (
                    self.context_titles[r.title.clone()].to_owned(),
                    r.target.clone(),
                )
            });
        let Some((title, target)) = matched else {
            self.context_menu.open = false;
            self.context_menu.anchor = None;
            return false;
        };

        let anchor = match &target {
            ContextTarget::ProcessHeader => ContextAnchor::ProcessHeader,
            ContextTarget::Process {
                pid, create_time, ..
            } => ContextAnchor::ProcessPid(*pid, *create_time),
            ContextTarget::Service { name, .. } => ContextAnchor::ServiceName(name.to_string()),
            ContextTarget::Startup { id, .. } => ContextAnchor::StartupId(id.to_string()),
            ContextTarget::UserSession { session_id } => ContextAnchor::UserSession(*session_id),
            ContextTarget::HunterPort { key, .. } => ContextAnchor::HunterPort(key.clone()),
        };

        let i18n = velt_core::i18n::strings();
        let sp = &i18n.ui_processes;
        let sm = &i18n.ui_modals;
        let sh = &i18n.ui_hunter;
        let items = match target {
            ContextTarget::ProcessHeader => vec![
                ContextMenuItem::action(
                    sp.ctx_choose_cols,
                    "",
                    true,
                    false,
                    false,
                    UiAction::OpenColPicker,
                ),
                ContextMenuItem::action(
                    sp.ctx_reset_cols,
                    "",
                    true,
                    false,
                    true,
                    UiAction::ResetProcCols,
                ),
            ],
            ContextTarget::Process {
                pid,
                create_time,
                has_children,
                is_expanded,
                is_suspended,
                has_exe,
                has_window,
                is_watched,
                is_explorer,
            } => {
                let mut list = vec![
                    ContextMenuItem::action(
                        sp.btn_end_task,
                        "Del",
                        pid > 4,
                        true,
                        false,
                        UiAction::EndProcessPid(pid, create_time),
                    ),
                    ContextMenuItem::action(
                        sp.btn_end_tree,
                        "",
                        pid > 4,
                        true,
                        false,
                        UiAction::KillProcessTreePid(pid, create_time),
                    ),
                    ContextMenuItem::action(
                        if is_suspended {
                            sp.ctx_resume_proc
                        } else {
                            sp.ctx_suspend_proc
                        },
                        "",
                        pid > 4,
                        false,
                        false,
                        UiAction::ToggleSuspendPid(pid, create_time),
                    ),
                    ContextMenuItem::action(
                        sp.btn_view_details,
                        sp.ctx_double_click,
                        true,
                        false,
                        false,
                        UiAction::OpenProInspectorPid(pid),
                    ),
                ];
                if has_children {
                    list.push(ContextMenuItem::action(
                        if is_expanded {
                            sp.ctx_collapse_children
                        } else {
                            sp.ctx_expand_children
                        },
                        "Enter",
                        true,
                        false,
                        false,
                        UiAction::ToggleExpandPid(pid),
                    ));
                }
                let perf_submenu = vec![
                    ContextMenuItem::action(
                        sp.btn_eco_mode,
                        "",
                        pid > 4,
                        false,
                        false,
                        UiAction::SetEfficiencyModePid(pid, create_time, true),
                    ),
                    ContextMenuItem::header(sp.ctx_cpu_prio, true),
                    ContextMenuItem::action(
                        sp.prio_high,
                        "",
                        pid > 4,
                        false,
                        false,
                        UiAction::SetProcessPriorityPid(pid, create_time, PriorityClass::High),
                    ),
                    ContextMenuItem::action(
                        sp.prio_normal,
                        "",
                        pid > 4,
                        false,
                        false,
                        UiAction::SetProcessPriorityPid(pid, create_time, PriorityClass::Normal),
                    ),
                    ContextMenuItem::action(
                        sp.prio_idle,
                        "",
                        pid > 4,
                        false,
                        false,
                        UiAction::SetProcessPriorityPid(pid, create_time, PriorityClass::Idle),
                    ),
                    ContextMenuItem::header(sp.label_io_prio, true),
                    ContextMenuItem::action(
                        IoPriority::VeryLow.label(),
                        "",
                        pid > 4,
                        false,
                        false,
                        UiAction::SetProcessIoPriorityPid(pid, create_time, IoPriority::VeryLow),
                    ),
                    ContextMenuItem::action(
                        IoPriority::Low.label(),
                        "",
                        pid > 4,
                        false,
                        false,
                        UiAction::SetProcessIoPriorityPid(pid, create_time, IoPriority::Low),
                    ),
                    ContextMenuItem::action(
                        IoPriority::Normal.label(),
                        "",
                        pid > 4,
                        false,
                        false,
                        UiAction::SetProcessIoPriorityPid(pid, create_time, IoPriority::Normal),
                    ),
                    ContextMenuItem::action(
                        IoPriority::High.label(),
                        "",
                        pid > 4,
                        false,
                        false,
                        UiAction::SetProcessIoPriorityPid(pid, create_time, IoPriority::High),
                    ),
                    ContextMenuItem::header(sp.ctx_mem_prio, true),
                    ContextMenuItem::action(
                        sp.mem_prio_1,
                        "",
                        pid > 4,
                        false,
                        false,
                        UiAction::SetProcessMemoryPriorityPid(pid, create_time, 1),
                    ),
                    ContextMenuItem::action(
                        sp.mem_prio_5,
                        "",
                        pid > 4,
                        false,
                        false,
                        UiAction::SetProcessMemoryPriorityPid(pid, create_time, 5),
                    ),
                    ContextMenuItem::header(sp.ctx_cpu_affinity, true),
                    ContextMenuItem::action(
                        sp.ctx_affinity_all_cores,
                        "",
                        pid > 4,
                        false,
                        false,
                        UiAction::SetProcessAffinityPresetPid(
                            pid,
                            create_time,
                            AffinityPreset::All,
                        ),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_affinity_pcores,
                        "",
                        pid > 4,
                        false,
                        false,
                        UiAction::SetProcessAffinityPresetPid(
                            pid,
                            create_time,
                            AffinityPreset::PCores,
                        ),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_affinity_ecores,
                        "",
                        pid > 4,
                        false,
                        false,
                        UiAction::SetProcessAffinityPresetPid(
                            pid,
                            create_time,
                            AffinityPreset::ECores,
                        ),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_trim_ws,
                        "",
                        pid > 4,
                        false,
                        true,
                        UiAction::EmptyWorkingSetPid(pid, create_time),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_add_watchdog,
                        "",
                        pid > 4,
                        false,
                        false,
                        UiAction::AddProcessRulePid(pid),
                    ),
                ];
                list.push(ContextMenuItem::submenu(
                    sp.ctx_sub_perf,
                    pid > 4,
                    true,
                    perf_submenu,
                ));

                let diag_submenu = vec![
                    ContextMenuItem::action(
                        if is_watched {
                            sp.ctx_stop_watch
                        } else {
                            sp.ctx_watch_proc
                        },
                        "",
                        pid > 4 && create_time > 0,
                        false,
                        false,
                        UiAction::ToggleWatchProcessPid(pid, create_time),
                    ),
                    ContextMenuItem::action(
                        sp.action_wait_chain,
                        "",
                        pid > 4,
                        false,
                        false,
                        UiAction::AnalyzeWaitChain(velt_core::ProcessKey::new(pid, create_time)),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_create_dump,
                        "",
                        pid > 4,
                        false,
                        false,
                        UiAction::WriteMinidumpPid(pid, create_time),
                    ),
                    ContextMenuItem::action(
                        sp.btn_attach_debugger,
                        "",
                        pid > 4,
                        false,
                        false,
                        UiAction::AttachDebuggerPid(pid, create_time),
                    ),
                    ContextMenuItem::action(
                        sp.btn_copy_sha256,
                        "",
                        has_exe,
                        false,
                        true,
                        UiAction::CopyProcessSha256Pid(pid),
                    ),
                    ContextMenuItem::action(
                        sp.btn_query_hash,
                        "",
                        has_exe,
                        false,
                        false,
                        UiAction::LookupProcessFileHashPid(pid),
                    ),
                ];
                list.push(ContextMenuItem::submenu(
                    sp.ctx_sub_diag,
                    true,
                    false,
                    diag_submenu,
                ));

                let copy_submenu = vec![
                    ContextMenuItem::action(
                        sp.ctx_copy_name,
                        "Ctrl+C",
                        true,
                        false,
                        false,
                        UiAction::CopyProcessNamePid(pid),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_copy_row_full,
                        "Ctrl+Shift+C",
                        true,
                        false,
                        false,
                        UiAction::CopyProcessRowPid(pid),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_copy_cmdline,
                        "",
                        true,
                        false,
                        false,
                        UiAction::CopyProcessCommandLinePid(pid),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_copy_path,
                        "",
                        has_exe,
                        false,
                        false,
                        UiAction::CopyProcessPathPid(pid),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_copy_pid,
                        "",
                        true,
                        false,
                        false,
                        UiAction::CopyProcessPid(pid),
                    ),
                ];
                list.push(ContextMenuItem::submenu(
                    sp.btn_copy,
                    true,
                    false,
                    copy_submenu,
                ));

                if has_window && pid > 4 {
                    let is_topmost = velt_core::is_window_topmost(pid);
                    let window_submenu = vec![
                        ContextMenuItem::action(
                            if is_topmost {
                                sp.ctx_unpin_win
                            } else {
                                sp.ctx_pin_win
                            },
                            "",
                            true,
                            false,
                            false,
                            UiAction::ToggleWindowTopmostPid(pid),
                        ),
                        ContextMenuItem::action(
                            sp.ctx_center_win,
                            "",
                            true,
                            false,
                            false,
                            UiAction::CenterWindowPid(pid),
                        ),
                    ];
                    list.push(ContextMenuItem::submenu(
                        sp.ctx_sub_window,
                        true,
                        false,
                        window_submenu,
                    ));
                }

                list.push(ContextMenuItem::action(
                    sp.ctx_open_location,
                    "",
                    has_exe,
                    false,
                    true,
                    UiAction::OpenProcessLocationPid(pid),
                ));
                if is_explorer {
                    list.push(ContextMenuItem::action(
                        sm.restart_explorer_title,
                        "",
                        true,
                        false,
                        false,
                        UiAction::RequestRestartExplorer,
                    ));
                }
                #[cfg(feature = "plus")]
                list.push(ContextMenuItem::action(
                    if velt_core::i18n::is_en() {
                        "Notify me when finished..."
                    } else {
                        "完成后通知我…"
                    },
                    "",
                    true,
                    false,
                    false,
                    UiAction::PlusNotifyWhenDone,
                ));
                list
            }
            ContextTarget::Service { name, running } => {
                vec![
                    ContextMenuItem::action(
                        sp.ctx_start_service,
                        "",
                        !running,
                        false,
                        false,
                        UiAction::ToggleService(Arc::clone(&name)),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_stop_service,
                        "",
                        running,
                        true,
                        false,
                        UiAction::ToggleService(Arc::clone(&name)),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_restart_service,
                        "",
                        true,
                        false,
                        false,
                        UiAction::RestartService(Arc::clone(&name)),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_copy_name,
                        "",
                        true,
                        false,
                        true,
                        UiAction::CopyServiceName(Arc::clone(&name)),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_copy_row,
                        "",
                        true,
                        false,
                        false,
                        UiAction::CopyServiceRow(Arc::clone(&name)),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_delete_service,
                        "",
                        true,
                        true,
                        true,
                        UiAction::RequestDeleteService(name),
                    ),
                ]
            }
            ContextTarget::Startup {
                id,
                enabled,
                has_cmd,
                can_delete,
            } => {
                let mut items = vec![
                    ContextMenuItem::action(
                        if enabled {
                            sp.ctx_disable_startup
                        } else {
                            sp.ctx_enable_startup
                        },
                        "",
                        true,
                        false,
                        false,
                        UiAction::ToggleStartup(Arc::clone(&id)),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_open_location,
                        "",
                        has_cmd,
                        false,
                        true,
                        UiAction::OpenStartupLocation(Arc::clone(&id)),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_copy_name,
                        "",
                        true,
                        false,
                        true,
                        UiAction::CopyStartupName(Arc::clone(&id)),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_copy_row,
                        "",
                        true,
                        false,
                        false,
                        UiAction::CopyStartupRow(Arc::clone(&id)),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_copy_cmd,
                        "",
                        has_cmd,
                        false,
                        false,
                        UiAction::CopyStartupCommand(Arc::clone(&id)),
                    ),
                ];
                if can_delete {
                    items.push(ContextMenuItem::action(
                        sp.ctx_delete_startup,
                        "",
                        true,
                        true,
                        true,
                        UiAction::RequestDeleteStartup(id),
                    ));
                } else {
                    items.push(ContextMenuItem::action(
                        sp.ctx_delete_startup,
                        sp.ctx_disable_only,
                        false,
                        false,
                        true,
                        UiAction::None,
                    ));
                }
                items
            }
            ContextTarget::UserSession { session_id } => {
                let session = self.sessions.iter().find(|s| s.session_id == session_id);
                let identified = self.user_session_can_manage(session_id);
                let connected =
                    session.is_some_and(|s| s.state != velt_core::SessionState::Disconnected);
                vec![
                    ContextMenuItem::action(
                        sp.ctx_disconnect_session,
                        "",
                        identified && connected,
                        false,
                        false,
                        UiAction::DisconnectSession(session_id),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_logoff_session,
                        "",
                        identified,
                        true,
                        false,
                        UiAction::RequestLogoffSession(session_id),
                    ),
                ]
            }
            ContextTarget::HunterPort {
                key,
                create_time,
                is_tcp,
            } => {
                let pid = key.pid;
                let key = Arc::new(key);
                let verified = create_time.filter(|&created| created > 0 && pid > 0);
                let locate = verified.map_or(UiAction::None, |created| {
                    UiAction::LocatePortPid(pid, created)
                });
                let mut items = vec![
                    ContextMenuItem::action(
                        sp.ctx_locate_inspect,
                        sp.ctx_double_click,
                        verified.is_some(),
                        false,
                        false,
                        locate,
                    ),
                    ContextMenuItem::action(
                        sp.ctx_copy_name,
                        "",
                        true,
                        false,
                        true,
                        UiAction::CopyHunterPortName(key.clone()),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_copy_row,
                        "",
                        true,
                        false,
                        false,
                        UiAction::CopyHunterPortRow(key.clone()),
                    ),
                    ContextMenuItem::action(
                        sp.ctx_copy_local_addr,
                        "",
                        true,
                        false,
                        false,
                        UiAction::CopyHunterPortAddress(key.clone()),
                    ),
                ];
                if is_tcp {
                    items.push(ContextMenuItem::action(
                        sp.ctx_cannot_close_single_conn,
                        "",
                        false,
                        false,
                        true,
                        UiAction::None,
                    ));
                }
                let can_end = verified.is_some() && pid > 4;
                items.push(ContextMenuItem::action(
                    if can_end {
                        sh.btn_end_locker
                    } else {
                        sp.ctx_protected_or_unverified
                    },
                    "",
                    can_end,
                    true,
                    !is_tcp,
                    verified
                        .filter(|_| can_end)
                        .map_or(UiAction::None, |created| {
                            UiAction::KillPortPid(key, created)
                        }),
                ));
                items
            }
        };

        self.overlay.menu = None;
        self.overlay.submenu = None;
        let preferred_width = matches!(anchor, ContextAnchor::UserSession(_)).then(|| {
            (self
                .painter
                .measure_text_width(&title, FontStyle::SmallMono)
                + 32.0)
                .ceil()
                .clamp(MENU_W, 360.0)
        });
        self.context_menu = ContextMenuState {
            open: true,
            x,
            y,
            title,
            anchor: Some(anchor),
            preferred_width,
            items,
            active_submenu: None,
            submenu_rect: None,
            submenu_scroll_y: 0.0,
            submenu_anchor: None,
        };
        self.context_menu_scroll = 0.0;
        self.menu_progress = if self.motion_enabled { 0.05 } else { 1.0 };
        true
    }
}
