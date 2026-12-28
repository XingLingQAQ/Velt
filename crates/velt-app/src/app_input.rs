//! Palette command execution, clipboard access and focused-text input keys for VeltApp.

use super::*;

impl VeltApp {
    pub(crate) fn fill_palette_suggestion(&mut self, index: usize) {
        let Some(ui) = &mut self.ui else { return };
        if !ui.palette_open || ui.close_modal_open {
            return;
        }
        let suggestions = ui.palette_suggestions(&self.state);
        if let Some((_, _, text)) = suggestions.get(index) {
            ui.palette_input.clone_from(text);
            ui.reset_palette_input_state();
            ui.palette_selected = 0;
            ui.reset_caret();
        }
    }

    pub(crate) fn execute_palette_command(&mut self, raw: &str) {
        let cmd = parse_palette_command(raw);
        if matches!(cmd, PaletteCommand::Elevate)
            && let Some(ui) = &mut self.ui
            && ui.is_elevated
        {
            ui.show_toast(velt_core::i18n::strings().app.already_elevated);
            return;
        }
        #[cfg(test)]
        if let Some(probe) = &mut self.input_probe {
            probe.commands.push(raw.to_owned());
            if !matches!(cmd, PaletteCommand::KillPort(_)) {
                return;
            }
        }
        match cmd {
            PaletteCommand::Empty => {}
            PaletteCommand::KillPort(port) => {
                // A port identifies neither a unique owner nor a process instance.
                // Only navigate to its results; require a separate explicit row action.
                if let Some(ui) = &mut self.ui {
                    ui.hunter_mode = HunterMode::Port;
                    ui.hunter_port_input = actions::fmt_u64(":", port as u64, "");
                    ui.clear_text_focus();
                    ui.show_toast(velt_core::i18n::strings().app.palette_select_port_first);
                }
                self.select_tab(ActiveTab::Hunter);
            }
            PaletteCommand::FindLock(path) => self.inspect_file_locks(&path),
            PaletteCommand::ServiceControl { op, name } => {
                if let Some(ui) = &mut self.ui {
                    let s = velt_core::i18n::strings();
                    ui.show_toast(actions::concat_str(
                        s.app.service_running_prefix,
                        &name,
                        s.app.service_running_suffix,
                    ));
                }
                let svc_slot = self.pending_services.clone();
                self.run_task(move || {
                    let s = velt_core::i18n::strings();
                    let res = match op {
                        ServiceOp::Start => start_service(&name),
                        ServiceOp::Stop => stop_service(&name),
                        ServiceOp::Restart => restart_service(&name),
                    };
                    match res {
                        Ok(()) => {
                            if let Ok(mut g) = svc_slot.lock() {
                                *g = Some(());
                            }
                            actions::concat_str(s.app.service_executed_prefix, &name, "")
                        }
                        Err(e) => actions::fmt_err(s.errors.service_action_failed, &e),
                    }
                });
            }
            PaletteCommand::EcoMode(target) => {
                let instances = self.resolve_target_instances(&target);
                self.run_task(move || {
                    let mut ok_cnt = 0usize;
                    for (pid, created) in instances {
                        if velt_core::set_efficiency_mode_for_instance(pid, Some(created), true)
                            .is_ok()
                        {
                            ok_cnt += 1;
                        }
                    }
                    let s = velt_core::i18n::strings();
                    actions::fmt_u64(
                        s.app.eco_enabled_count_prefix,
                        ok_cnt as u64,
                        s.app.eco_enabled_count_suffix,
                    )
                });
            }
            PaletteCommand::TrimMemory(target) => {
                let instances = self.resolve_target_instances(&target);
                self.run_task(move || {
                    let mut ok_cnt = 0usize;
                    for (pid, created) in instances {
                        if velt_core::empty_working_set_for_instance(pid, Some(created)).is_ok() {
                            ok_cnt += 1;
                        }
                    }
                    let s = velt_core::i18n::strings();
                    actions::fmt_u64(
                        s.app.trimmed_ws_count_prefix,
                        ok_cnt as u64,
                        s.app.trimmed_ws_count_suffix,
                    )
                });
            }
            PaletteCommand::CleanMemory { deep } => {
                let mode = if deep {
                    MemoryCleanMode::Deep
                } else {
                    MemoryCleanMode::Gentle
                };
                self.run_memory_clean(mode);
            }
            PaletteCommand::FlushDns => {
                self.run_flush_dns();
            }
            PaletteCommand::SetThemeDark(dark) => {
                {
                    let mut st = self.pill_shared.borrow_mut();
                    st.settings.theme_follow_system = false;
                    st.settings.theme_dark = dark;
                    st.save_settings();
                }
                self.sync_theme(self.hwnd.unwrap_or_default());
                if let Some(ui) = &mut self.ui {
                    let s = velt_core::i18n::strings();
                    ui.show_toast(if dark {
                        s.app.theme_switched_dark
                    } else {
                        s.app.theme_switched_light
                    });
                }
            }
            PaletteCommand::Elevate => {
                let ok = self.request_elevated_takeover(self.hwnd);
                if let Some(ui) = &mut self.ui {
                    let s = velt_core::i18n::strings();
                    ui.show_toast(if ok {
                        s.app.uac_requesting
                    } else {
                        s.app.uac_cancelled_or_failed
                    });
                }
            }
            PaletteCommand::RunTask => {
                if let Some(ui) = &mut self.ui {
                    ui.run_modal_open = true;
                    ui.set_focused_input(FocusedInput::RunInput);
                }
            }
            PaletteCommand::RestartExplorer => {
                if let Some(ui) = &mut self.ui {
                    ui.open_restart_explorer_confirm();
                }
            }
            PaletteCommand::FuzzyJump(q) => {
                let lower = q.trim().to_ascii_lowercase();
                if let Some(rest) = lower.strip_prefix("tab ") {
                    let target = match rest.trim() {
                        "processes" | "进程" => Some(ActiveTab::Processes),
                        "performance" | "perf" | "性能" => Some(ActiveTab::Performance),
                        "startup" | "启动" => Some(ActiveTab::Startup),
                        "users" | "用户" => Some(ActiveTab::Users),
                        "services" | "服务" => Some(ActiveTab::Services),
                        "network" | "网络" | "hunter" | "占用" | "端口" => {
                            Some(ActiveTab::Hunter)
                        }
                        "settings" | "设置" => Some(ActiveTab::Settings),
                        _ => None,
                    };
                    if let Some(tab) = target {
                        self.select_tab(tab);
                        return;
                    }
                }
                if let Some(pid_str) = lower.strip_prefix("pid ")
                    && let Ok(pid) = pid_str.trim().parse::<u32>()
                {
                    if !self.state.reveal_process(pid) {
                        self.state.select_process(pid);
                    }
                    if let Some(ui) = &mut self.ui {
                        ui.drawer_open = true;
                        ui.set_active_tab(ActiveTab::Processes);
                        ui.scroll_to_pid(&self.state, pid);
                    }
                    self.refresh_selected_detail();
                    return;
                }
                self.state.search_query = q;
                if let Some(ui) = &mut self.ui {
                    ui.set_active_tab(ActiveTab::Processes);
                    ui.reset_scroll();
                }
            }
        }
    }

    pub(crate) fn focused_text_is_empty(&self) -> bool {
        self.ui
            .as_ref()
            .is_none_or(|ui| ui.focused_text_is_empty(&self.state.search_query))
    }

    pub(crate) fn pop_char_focused_text(&mut self) -> bool {
        self.ui
            .as_mut()
            .is_some_and(|ui| ui.pop_char_focused_text(&mut self.state.search_query))
    }

    pub(crate) fn pop_word_focused_text(&mut self) -> bool {
        self.ui
            .as_mut()
            .is_some_and(|ui| ui.pop_word_focused_text(&mut self.state.search_query))
    }

    pub(crate) fn read_input_clipboard(&mut self, hwnd: HWND) -> Option<String> {
        #[cfg(test)]
        if let Some(probe) = &self.input_probe {
            return probe.clipboard.clone();
        }
        match read_from_clipboard_checked(hwnd)? {
            velt_win32::ClipboardRead::Text(text) => Some(text),
            other => {
                if let Some(ui) = &mut self.ui {
                    let s = velt_core::i18n::strings();
                    ui.show_toast(if matches!(other, velt_win32::ClipboardRead::TooLong) {
                        s.app.clipboard_too_long
                    } else {
                        s.app.clipboard_invalid_unicode
                    });
                }
                self.ensure_animating(hwnd);
                invalidate(hwnd);
                None
            }
        }
    }

    pub(crate) fn copy_sequence(&self) -> u32 {
        #[cfg(test)]
        if let Some(probe) = &self.input_probe {
            return probe.clipboard_sequence;
        }
        velt_win32::clipboard_sequence()
    }

    pub(crate) fn begin_copy(&self) -> CopyTicket {
        if let Some(worker) = &self.copy_path_worker {
            worker.cancel();
        }
        let sequence = self.copy_sequence();
        self.pending_clipboard
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .begin(sequence)
    }

    pub(crate) fn write_input_clipboard(&mut self, hwnd: HWND, text: &str) -> bool {
        self.begin_copy();
        self.commit_clipboard(hwnd, text, None)
    }

    pub(crate) fn commit_clipboard(
        &mut self,
        hwnd: HWND,
        text: &str,
        expected: Option<u32>,
    ) -> bool {
        #[cfg(test)]
        if let Some(probe) = &mut self.input_probe {
            if expected.is_some_and(|seq| seq == 0 || seq != probe.clipboard_sequence) {
                return false;
            }
            if probe.clipboard_writable {
                probe.clipboard = Some(text.to_owned());
                probe.clipboard_sequence = probe.clipboard_sequence.wrapping_add(1);
            }
            return probe.clipboard_writable;
        }
        copy_to_clipboard_if_current(hwnd, text, expected)
    }

    pub(crate) fn finish_copy(
        &mut self,
        hwnd: HWND,
        ticket: CopyTicket,
        text: &str,
        success: &str,
    ) -> bool {
        if ticket.request
            != self
                .pending_clipboard
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .request
        {
            return false;
        }
        let s = velt_core::i18n::strings();
        let message = if text.is_empty() {
            s.app.clipboard_nothing_to_copy
        } else if ticket.sequence == 0 || ticket.sequence != self.copy_sequence() {
            s.app.clipboard_changed_not_overwritten
        } else if self.commit_clipboard(hwnd, text, Some(ticket.sequence)) {
            success
        } else {
            s.app.clipboard_copy_unconfirmed
        };
        if let Some(ui) = &mut self.ui {
            ui.show_toast(message);
        }
        self.ensure_animating(hwnd);
        true
    }

    pub(crate) fn handle_close_key(&mut self, hwnd: HWND, vk: u16) -> bool {
        let Some(ui) = &mut self.ui else { return false };
        if !ui.close_modal_open {
            return false;
        }
        if vk == 0x1B {
            ui.dismiss_close_modal();
            self.sync_caret_timer(hwnd, true);
            self.ensure_animating(hwnd);
            invalidate(hwnd);
        }
        true
    }

    pub(crate) fn insert_str_focused_text(&mut self, text: &str) -> bool {
        let Some(ui) = &mut self.ui else { return false };
        let changed = ui.insert_str_focused_text(&mut self.state.search_query, text);
        if changed && ui.is_input_focused(FocusedInput::Search) {
            self.clear_selection_if_hidden();
        }
        changed
    }

    pub(crate) fn insert_char_focused_text(&mut self, ch: char) -> bool {
        self.ui
            .as_mut()
            .is_some_and(|ui| ui.insert_char_focused_text(&mut self.state.search_query, ch))
    }

    /// Shared caret/navigation key routing for the active text input.
    pub(crate) fn handle_text_caret_key(&mut self, hwnd: HWND, vk: u16, ctrl: bool) -> bool {
        let is_delete = vk == 0x2E;
        let is_horizontal = matches!(vk, 0x23 | 0x24 | 0x25 | 0x27);
        let is_vertical = matches!(vk, 0x26 | 0x28);
        if !is_delete && !is_horizontal && !is_vertical {
            return false;
        }
        if is_delete {
            if let Some(ui) = &mut self.ui {
                ui.delete_forward_focused_text(&mut self.state.search_query);
            }
        } else if is_horizontal {
            let shift = is_shift_down();
            if let Some(ui) = &mut self.ui {
                ui.move_focused_caret(&self.state.search_query, vk, ctrl, shift);
            }
        } else if let Some(ui) = &mut self.ui {
            ui.clear_focused_selection();
        }
        self.sync_caret_timer(hwnd, true);
        invalidate(hwnd);
        true
    }
}
