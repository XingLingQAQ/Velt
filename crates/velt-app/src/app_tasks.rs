//! Background task dispatch, memory-cleaning and global hotkey setup for `VeltApp`.

use super::*;

impl VeltApp {
    pub(crate) fn run_task(&mut self, task: impl FnOnce() -> String + Send + 'static) -> bool {
        self.run_notice_task(move || (ToastTone::Info, task()))
    }

    pub(crate) fn run_notice_task(
        &mut self,
        task: impl FnOnce() -> (ToastTone, String) + Send + 'static,
    ) -> bool {
        #[cfg(test)]
        if let Some(probe) = &mut self.input_probe {
            probe.tasks += 1;
            return true;
        }
        self.run_boxed_task(Box::new(task))
    }

    // Share the completion adapter instead of specializing it for every action.
    #[inline(never)]
    fn run_boxed_task(&mut self, task: Box<dyn FnOnce() -> (ToastTone, String) + Send>) -> bool {
        let id = self
            .pending_toast
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .start();
        let Some(id) = id else {
            if let Some(ui) = &mut self.ui {
                ui.show_toast_with_tone(
                    ToastTone::Warning,
                    velt_core::i18n::strings().app.task_queue_full,
                );
            }
            return false;
        };
        let slot = self.pending_toast.clone();
        let hwnd = self.hwnd.map_or(0, |h| h.0 as isize);
        self.spawn_receipt_worker(id, slot, hwnd, task)
    }

    fn spawn_receipt_worker(
        &mut self,
        id: u64,
        slot: Arc<Mutex<ActionReceipts>>,
        hwnd: isize,
        task: Box<dyn FnOnce() -> (ToastTone, String) + Send>,
    ) -> bool {
        if let Err(err) = std::thread::Builder::new()
            .name("velt-action".into())
            .spawn(Box::new(move || {
                let msg = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task))
                    .unwrap_or_else(|_| {
                        (
                            ToastTone::Error,
                            velt_core::i18n::strings()
                                .app
                                .bg_task_interrupted
                                .to_owned(),
                        )
                    });
                slot.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .finish(id, msg);
                if hwnd != 0 {
                    post_snapshot_ready(hwnd);
                }
            }) as Box<dyn FnOnce() + Send>)
        {
            self.pending_toast
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .finish(
                    id,
                    (
                        ToastTone::Error,
                        format!(
                            "{}{err}",
                            velt_core::i18n::strings().app.task_start_failed_prefix
                        ),
                    ),
                );
            if hwnd != 0 {
                post_snapshot_ready(hwnd);
            }
            return false;
        }
        true
    }

    pub(crate) fn run_flush_dns(&mut self) {
        self.run_task(|| {
            let s = velt_core::i18n::strings();
            match flush_dns_cache() {
                Ok(()) => s.app.dns_flushed.to_owned(),
                Err(CoreError::AccessDenied) | Err(CoreError::Win32(5)) => {
                    s.app.dns_flush_admin_required.to_owned()
                }
                Err(e) => actions::fmt_err(s.errors.flush_dns_failed, &e),
            }
        });
    }

    pub(crate) fn complete_automatic_clean(
        &mut self,
        trigger: CleanTrigger,
        ok: bool,
        now: std::time::Instant,
    ) {
        let last = match trigger {
            CleanTrigger::Threshold => &mut self.last_auto_clean,
            CleanTrigger::Scheduled => &mut self.last_interval_clean,
            _ => return,
        };
        if ok {
            *last = Some(now);
            self.automatic_clean_retry = None;
        } else {
            self.automatic_clean_retry = Some(now + std::time::Duration::from_secs(60));
        }
    }

    pub(crate) fn record_memory_clean(
        &mut self,
        trigger: CleanTrigger,
        report: &MemoryCleanReport,
    ) {
        if let Some(ui) = &mut self.ui {
            ui.last_mem_clean_summary = Some(report.message.clone());
            ui.mem_last_freed_bytes = Some(report.freed_bytes);
            ui.mem_session_freed_bytes = ui
                .mem_session_freed_bytes
                .saturating_add(report.freed_bytes);
            refresh_memory_overview(ui, &self.state);
            ui.mem_clean_logs.insert(
                0,
                MemoryCleanLogEntry {
                    timestamp_unix: now_unix_secs(),
                    trigger: trigger.label(),
                    before_pct: report.before_pct,
                    after_pct: report.after_pct,
                    freed_bytes: report.freed_bytes,
                },
            );
            if ui.mem_clean_logs.len() > MAX_CLEAN_LOG_ENTRIES {
                ui.mem_clean_logs.truncate(MAX_CLEAN_LOG_ENTRIES);
            }
            ui.finish_memory_clean_animation(report.freed_bytes);
            let _ = save_clean_history(&ui.mem_clean_logs);
        }
    }

    #[inline(never)]
    pub(crate) fn configure_global_hotkey(
        &mut self,
        hwnd: HWND,
        slot: u8,
        hotkey: Option<velt_core::HotkeyConfig>,
        save: bool,
    ) {
        let id = match slot {
            0 => velt_win32::HOTKEY_ID_TOGGLE_WINDOW,
            1 => velt_win32::HOTKEY_ID_TOGGLE_PILL,
            2 => velt_win32::HOTKEY_ID_MEMORY_CLEAN,
            3 => velt_win32::HOTKEY_ID_HUNTER,
            _ => return,
        };
        let registered = &mut self.registered_hotkeys[slot as usize];
        let (actual, error) = replace_binding(
            *registered,
            hotkey,
            || velt_win32::release_registered_hotkey(hwnd, id),
            |key| velt_win32::register_free_hotkey(hwnd, id, key),
        );
        *registered = actual;
        let mut shared = self.pill_shared.borrow_mut();
        let field = match slot {
            0 => &mut shared.settings.toggle_window_hotkey,
            1 => &mut shared.settings.toggle_pill_hotkey,
            2 => &mut shared.settings.memory_clean_hotkey,
            _ => &mut shared.settings.hunter_hotkey,
        };
        *field = actual;
        if save {
            shared.save_settings();
        }
        if let Some(ui) = &mut self.ui {
            match slot {
                0 => ui.toggle_window_hotkey = actual,
                1 => ui.toggle_pill_hotkey = actual,
                2 => ui.memory_clean_hotkey = actual,
                _ => ui.hunter_hotkey = actual,
            }
            ui.hotkey_recording = false;
            ui.hotkey_recording_slot = None;
            ui.hotkey_error = error;
            if let Some(message) = error {
                ui.queue_alert(message.into());
            }
        }
    }

    pub(crate) fn configure_memory_hotkey(
        &mut self,
        hwnd: HWND,
        hotkey: Option<velt_core::HotkeyConfig>,
        save: bool,
    ) {
        self.configure_global_hotkey(hwnd, 2, hotkey, save);
    }

    pub(crate) fn run_memory_clean_targets_with_trigger(
        &mut self,
        mode: MemoryCleanMode,
        targets: MemoryCleanTargets,
        trigger: CleanTrigger,
    ) -> bool {
        if targets.is_empty() {
            if trigger == CleanTrigger::Manual
                && let Some(ui) = &mut self.ui
            {
                ui.show_toast_with_tone(
                    ToastTone::Warning,
                    velt_core::i18n::choose("请先选择清理项目", "Select items first"),
                );
            }
            return false;
        }
        let Some(guard) = CleanInFlightGuard::try_acquire(&self.clean_in_flight) else {
            if trigger == CleanTrigger::Manual
                && let Some(ui) = &mut self.ui
            {
                ui.show_toast(velt_core::i18n::strings().app.mem_clean_in_progress);
            }
            return false;
        };
        let queue = self.pending_clean.clone();
        #[cfg(feature = "plus")]
        let svc_accel = Arc::clone(&self.plus_service_accelerated);
        let accepted = self.run_notice_task(move || {
            let _guard = guard;
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                #[cfg(feature = "plus")]
                let (mut report, service_pipe_state, clean_succeeded) =
                    actions::plus::clean_system_memory_prefer_service(mode, targets);
                #[cfg(not(feature = "plus"))]
                let (mut report, clean_succeeded) = {
                    let (report, ok) =
                        velt_core::clean_system_memory_with_targets_status(mode, targets);
                    (report, ok)
                };
                #[cfg(feature = "plus")]
                if let Some(ok) = service_pipe_state {
                    svc_accel.store(if ok { 2 } else { 1 }, Ordering::Release);
                }
                if trigger == CleanTrigger::Hotkey && clean_succeeded {
                    let s = velt_core::i18n::strings();
                    report.message.clear();
                    report.message.push_str(s.app.mem_clean_hotkey_freed_prefix);
                    velt_core::write_freed_bytes(&mut report.message, report.freed_bytes);
                    if report.elevated_needed {
                        report
                            .message
                            .push_str(s.app.mem_clean_partial_admin_suffix);
                    }
                }
                (report, clean_succeeded)
            }));
            let (report, ok) = result.unwrap_or_else(|_| {
                (
                    MemoryCleanReport {
                        mode,
                        before_used: 0,
                        after_used: 0,
                        freed_bytes: 0,
                        before_pct: 0,
                        after_pct: 0,
                        elevated_needed: false,
                        message: velt_core::i18n::strings()
                            .app
                            .bg_task_interrupted
                            .to_owned(),
                    },
                    false,
                )
            });
            let message = report.message.clone();
            queue
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((trigger, report, ok));
            (
                if ok {
                    ToastTone::Info
                } else {
                    ToastTone::Error
                },
                message,
            )
        });
        if accepted && let Some(ui) = &mut self.ui {
            ui.start_memory_clean_animation();
        }
        accepted
    }

    pub(crate) fn run_memory_clean_with_trigger(
        &mut self,
        mode: MemoryCleanMode,
        trigger: CleanTrigger,
    ) {
        self.run_memory_clean_targets_with_trigger(
            mode,
            MemoryCleanTargets::from_mode(mode),
            trigger,
        );
    }

    pub(crate) fn run_memory_clean(&mut self, mode: MemoryCleanMode) {
        self.run_memory_clean_with_trigger(mode, CleanTrigger::Manual);
    }

    pub(crate) fn run_memory_clean_targets(&mut self, targets: MemoryCleanTargets) {
        self.run_memory_clean_targets_with_trigger(
            MemoryCleanMode::Gentle,
            targets,
            CleanTrigger::Manual,
        );
    }
}
