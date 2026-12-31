//! Update checks, pill/taskbar window lifecycle and toggle state for `VeltApp`.

use super::*;

impl VeltApp {
    pub(crate) fn spawn_update_check(
        &mut self,
        raw_hwnd: isize,
        delay_secs: u64,
        reason: UpdateCheckReason,
    ) {
        if self.update_in_flight {
            return;
        }
        self.update_generation = self.update_generation.wrapping_add(1);
        if delay_secs > 0 {
            let turn = self.update_generation;
            #[cfg(test)]
            if self.input_probe.is_some() {
                let _ = self.update_tx.send(UpdateWorkerMsg::StartupDue(turn));
                return;
            }
            let tx = self.update_tx.clone();
            if let Err(err) = std::thread::Builder::new()
                .name("velt-startup-clock".into())
                .spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(delay_secs));
                    if tx.send(UpdateWorkerMsg::StartupDue(turn)).is_ok() {
                        post_snapshot_ready(raw_hwnd);
                    }
                })
                && let Some(ui) = &mut self.ui
            {
                ui.update_status = UpdateStatus::Error(err.to_string());
            }
            return;
        }
        self.update_in_flight = true;
        if let Some(ui) = &mut self.ui {
            ui.update_status = UpdateStatus::Checking;
        }
        #[cfg(test)]
        if let Some(probe) = &mut self.input_probe {
            probe.tasks += 1;
            return;
        }
        let tx = self.update_tx.clone();
        let spawned = std::thread::Builder::new()
            .name("velt-update-check".to_owned())
            .spawn(move || {
                use velt_core::ReleaseEdition;
                let edition = if cfg!(feature = "plus") {
                    ReleaseEdition::Plus
                } else {
                    match velt_ui::theme::ThemeId::compiled_default().id() {
                        "fluent" => ReleaseEdition::Fluent,
                        "neutral" => ReleaseEdition::Neutral,
                        _ => ReleaseEdition::Paper,
                    }
                };
                let res = check_latest_release_for(env!("CARGO_PKG_VERSION"), edition);
                let completed_at = now_unix_secs();
                let _ = tx.send(UpdateWorkerMsg::Checked {
                    reason,
                    completed_at,
                    result: res,
                });
                post_snapshot_ready(raw_hwnd);
            });
        if let Err(err) = spawned {
            self.update_in_flight = false;
            if let Some(ui) = &mut self.ui {
                ui.update_status = UpdateStatus::Error(format!(
                    "{}{err}",
                    velt_core::i18n::strings()
                        .app
                        .update_thread_start_failed_prefix
                ));
            }
        }
    }

    pub(crate) fn spawn_update_download(
        &mut self,
        raw_hwnd: isize,
        tag_name: String,
        download_url: String,
        sha256sums_url: Option<String>,
    ) {
        if self.update_in_flight {
            return;
        }
        self.update_generation = self.update_generation.wrapping_add(1);
        self.update_in_flight = true;
        #[cfg(test)]
        if let Some(probe) = &mut self.input_probe {
            probe.tasks += 1;
            return;
        }
        if let Some(ui) = &mut self.ui {
            ui.update_status = UpdateStatus::Downloading {
                latest_tag: tag_name.clone(),
            };
        }
        let tx = self.update_tx.clone();
        std::thread::spawn(Box::new(move || {
            let res = download_and_apply_update(&download_url, sha256sums_url.as_deref())
                .map(|_| ())
                .map_err(|e| e.to_string());
            let _ = tx.send(UpdateWorkerMsg::Downloaded {
                tag_name,
                result: res,
            });
            post_snapshot_ready(raw_hwnd);
        }) as Box<dyn FnOnce() + Send>);
    }

    pub(crate) fn consume_update_messages(&mut self, hwnd: HWND) -> bool {
        let mut dirty = false;
        while let Ok(msg) = self.update_rx.try_recv() {
            if let UpdateWorkerMsg::StartupDue(turn) = &msg {
                let permitted = self.pill_shared.borrow().settings.effective_update_policy()
                    != UpdatePolicy::Manual;
                if *turn == self.update_generation && !self.update_in_flight && permitted {
                    self.spawn_update_check(hwnd.0 as isize, 0, UpdateCheckReason::Startup);
                    dirty = true;
                }
                continue;
            }
            dirty = true;
            self.update_in_flight = false;
            match msg {
                UpdateWorkerMsg::StartupDue(_) => continue,
                UpdateWorkerMsg::Checked {
                    reason,
                    completed_at,
                    result,
                } => {
                    let (update_policy, skipped_version) = {
                        let mut st = self.pill_shared.borrow_mut();
                        let policy = st.settings.effective_update_policy();
                        if reason == UpdateCheckReason::Startup && policy == UpdatePolicy::Manual {
                            if let Some(ui) = &mut self.ui
                                && ui.update_status == UpdateStatus::Checking
                            {
                                ui.update_status = UpdateStatus::Idle;
                            }
                            continue;
                        }
                        st.settings.last_update_check = Some(completed_at);
                        st.save_settings();
                        (policy, st.settings.skipped_version.clone())
                    };
                    if let Some(ui) = &mut self.ui {
                        ui.last_update_check = Some(completed_at);
                    }
                    match result {
                        Ok(info) => {
                            if info.is_newer {
                                let skipped =
                                    skipped_version.as_deref() == Some(info.tag_name.as_str());

                                let tag = info.tag_name.clone();
                                let auto_install_target = if reason == UpdateCheckReason::Startup
                                    && !skipped
                                    && update_policy == UpdatePolicy::Auto
                                    && info.prerelease != Some(true)
                                {
                                    match (info.download_url.clone(), info.sha256sums_url.clone()) {
                                        (Some(dl_url), Some(sums_url)) => Some((dl_url, sums_url)),
                                        _ => None,
                                    }
                                } else {
                                    None
                                };
                                let visible = !hwnd.0.is_null()
                                    // SAFETY: hwnd is the live main window handle.
                                    && unsafe {
                                        IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool()
                                    };
                                if let Some(ui) = &mut self.ui {
                                    ui.update_status = UpdateStatus::Available {
                                        latest_tag: info.tag_name,
                                        html_url: info.html_url,
                                        download_url: info.download_url,
                                        sha256sums_url: info.sha256sums_url,
                                        summary: info.body_summary,
                                        asset_size_bytes: info.asset_size_bytes,
                                        published_at: info.published_at,
                                        prerelease: info.prerelease,
                                        skipped,
                                    };
                                    if skipped || auto_install_target.is_some() {
                                        if self.pending_update_popup_tag.as_deref()
                                            == Some(tag.as_str())
                                        {
                                            self.pending_update_popup_tag = None;
                                        }
                                        ui.update_popup_visible = false;
                                    } else if reason == UpdateCheckReason::Manual
                                        || self.shown_update_popup_tag.as_deref()
                                            != Some(tag.as_str())
                                    {
                                        if visible {
                                            ui.update_popup_visible = true;
                                            self.shown_update_popup_tag = Some(tag.clone());
                                            self.pending_update_popup_tag = None;
                                        } else {
                                            self.pending_update_popup_tag = Some(tag.clone());
                                        }
                                    }
                                }
                                if let Some((dl_url, sums_url)) = auto_install_target {
                                    self.spawn_update_download(
                                        hwnd.0 as isize,
                                        tag,
                                        dl_url,
                                        Some(sums_url),
                                    );
                                }
                            } else {
                                self.pending_update_popup_tag = None;
                                if let Some(ui) = &mut self.ui {
                                    ui.update_status = UpdateStatus::UpToDate {
                                        latest_tag: info.tag_name,
                                    };
                                    ui.update_popup_visible = false;
                                }
                            }
                        }
                        Err(err) => {
                            if let Some(ui) = &mut self.ui {
                                ui.update_status = UpdateStatus::Error(err);
                            }
                        }
                    }
                }
                UpdateWorkerMsg::Downloaded {
                    tag_name,
                    result: Ok(()),
                } => {
                    if let Some(ui) = &mut self.ui {
                        let notice = format!(
                            "{tag_name}{}",
                            velt_core::i18n::strings().app.update_manual_verify_suffix
                        );
                        ui.update_status = UpdateStatus::ReadyToRestart {
                            latest_tag: tag_name,
                        };
                        ui.show_toast(notice);
                    }
                }
                UpdateWorkerMsg::Downloaded {
                    result: Err(err), ..
                } => {
                    if let Some(ui) = &mut self.ui {
                        ui.update_status = UpdateStatus::Error(err.clone());
                        ui.show_toast(actions::concat_str(
                            velt_core::i18n::strings().app.auto_update_failed_prefix,
                            &err,
                            "",
                        ));
                    }
                }
            }
        }
        dirty
    }

    pub(crate) fn request_elevated_takeover(&self, hwnd: Option<HWND>) -> bool {
        let old_pid = std::process::id();
        let bounds = hwnd.and_then(get_window_bounds);
        let hidden = hwnd.is_some_and(|h| {
            // SAFETY: h is the live main window handle.
            unsafe { !windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(h).as_bool() }
        });
        let tab = self
            .ui
            .as_ref()
            .map(|u| u.active_tab.nav_index() as u8)
            .unwrap_or(0);
        let args = format_takeover_args(old_pid, bounds, tab, hidden);
        relaunch_elevated_with_args(&args)
    }

    pub(crate) fn ensure_pill_created(&mut self) -> Option<HWND> {
        if let Some(ph) = self.pill_shared.borrow().pill_hwnd {
            return Some(ph);
        }
        let (pos, opacity, theme, hw_accel, cfg, has_gpu, has_disk) = {
            let st = self.pill_shared.borrow();
            (
                st.settings.floating_pill_pos,
                st.settings.floating_pill_opacity,
                st.theme,
                st.settings.hardware_acceleration,
                pill_cfg_from_settings(&st.settings),
                st.gpu_pct.is_some(),
                st.disk_pct.is_some(),
            )
        };
        let scale = (self.dpi.max(96) as f32) / 96.0;
        let (lw, lh) = pill_dimensions_for_theme(&theme, &cfg, has_gpu, has_disk);
        let w = (lw * scale).round() as i32;
        let h = (lh * scale).round() as i32;
        let mut view = FloatingPillView::new(self.dpi, theme).ok()?;
        view.set_render_preference(if hw_accel {
            RenderPreference::Auto
        } else {
            RenderPreference::Software
        });
        let handler = AppPillHandler {
            shared: self.pill_shared.clone(),
            view: Some(view),
            role: PillRole::Floating,
        };
        let ph = create_pill_window(w, h, pos, opacity, handler).ok()?;
        self.pill_shared.borrow_mut().pill_hwnd = Some(ph);
        sync_floating_pill_layout(&self.pill_shared);
        Some(ph)
    }

    pub(crate) fn ensure_taskbar_created(&mut self) -> Option<HWND> {
        if let Some(th) = self.pill_shared.borrow().taskbar_hwnd {
            return Some(th);
        }
        let (theme, hw_accel, monitor, tb_cfg, has_gpu, has_disk) = {
            let st = self.pill_shared.borrow();
            (
                st.theme,
                st.settings.hardware_acceleration,
                st.settings.taskbar_display_monitor,
                taskbar_cfg_from_settings(&st.settings, st.taskbar_vertical, st.taskbar_dark),
                st.gpu_pct.is_some(),
                st.disk_pct.is_some(),
            )
        };
        let dpi = velt_win32::query_taskbar_dpi_on(monitor).max(96);
        let scale = dpi as f32 / 96.0;
        let (lw, lh) = taskbar_dimensions_for_theme(&theme, &tb_cfg, has_gpu, has_disk);
        let w = (lw * scale).round() as i32;
        let h = (lh * scale).round() as i32;
        let mut view = FloatingPillView::new(dpi, theme).ok()?;
        view.set_render_preference(if hw_accel {
            RenderPreference::Auto
        } else {
            RenderPreference::Software
        });
        let handler = AppPillHandler {
            shared: self.pill_shared.clone(),
            view: Some(view),
            role: PillRole::Taskbar,
        };
        let th = create_pill_window(w, h, None, 100, handler).ok()?;
        let radius = if tb_cfg.vertical {
            (10.0 * scale).round() as i32
        } else {
            h / 2
        };
        apply_pill_region(th, w, h, radius);
        self.pill_shared.borrow_mut().taskbar_hwnd = Some(th);
        sync_taskbar_display_layout(&self.pill_shared);
        Some(th)
    }

    pub(crate) fn set_floating_pill_enabled(&mut self, enabled: bool) {
        {
            let mut st = self.pill_shared.borrow_mut();
            st.settings.floating_pill_enabled = enabled;
            st.save_settings();
        }
        if let Some(ui) = &mut self.ui {
            let s = velt_core::i18n::strings();
            ui.floating_pill_enabled = enabled;
            ui.show_toast(if enabled {
                s.app.pill_enabled
            } else {
                s.app.pill_disabled
            });
        }
        if enabled {
            let _ = self.ensure_pill_created();
        }
        sync_floating_pill_layout(&self.pill_shared);
        if let Some(hwnd) = self.hwnd {
            invalidate(hwnd);
        }
    }

    pub(crate) fn set_taskbar_display_enabled(&mut self, enabled: bool) {
        {
            let mut st = self.pill_shared.borrow_mut();
            st.settings.taskbar_display_enabled = enabled;
            if let Some(dark) = query_system_taskbar_dark_mode() {
                st.taskbar_dark = dark;
            }
            st.save_settings();
        }
        if let Some(ui) = &mut self.ui {
            let s = velt_core::i18n::strings();
            ui.taskbar_display_enabled = enabled;
            ui.show_toast(if enabled {
                s.app.taskbar_enabled
            } else {
                s.app.taskbar_disabled
            });
        }
        if enabled {
            let _ = self.ensure_taskbar_created();
        }
        sync_taskbar_display_layout(&self.pill_shared);
        if let Some(hwnd) = self.hwnd {
            invalidate(hwnd);
        }
    }
}
