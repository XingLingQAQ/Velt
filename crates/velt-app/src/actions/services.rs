//! Application action handlers for services, startup entries, and user sessions.
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use velt_core::{
    CoreError, ServiceStatus, StartupSource, add_startup_item, delete_service,
    disconnect_session_for_instance, is_protected_startup_item, logoff_session_for_instance,
    observe_service_start, remove_startup_item, restart_service, set_startup_enabled,
    start_service, stop_service,
};
use velt_ui::{ToastTone, UiAction, extract_exe_from_cmd};
use windows::Win32::Foundation::HWND;

use super::DispatchFlow;
use crate::{
    VeltApp, format_takeover_args, get_window_bounds, open_file_location, pick_startup_file_dialog,
    relaunch_elevated_with_args,
};

pub(crate) fn handle(app: &mut VeltApp, hwnd: HWND, action: &UiAction) -> Option<DispatchFlow> {
    match action {
        UiAction::ToggleStartup(id) => {
            let item = app
                .ui
                .as_ref()
                .and_then(|u| u.startups.iter().find(|s| s.id.as_str() == id.as_ref()))
                .cloned();
            if let Some(item) = item {
                let target = !item.enabled;
                let takeover_args = format_takeover_args(
                    std::process::id(),
                    get_window_bounds(hwnd),
                    app.ui
                        .as_ref()
                        .map(|u| u.active_tab.nav_index() as u8)
                        .unwrap_or(0),
                    false,
                );
                let slot = app.pending_services.clone();
                app.run_notice_task(move || {
                    let result = set_startup_enabled(&item, target);
                    let mut tone = if result.is_ok() {
                        ToastTone::Success
                    } else {
                        ToastTone::Error
                    };
                    let message = match result {
                        Ok(()) => {
                            if let Ok(mut slot) = slot.lock() {
                                *slot = Some(());
                            }
                            let s = velt_core::i18n::strings();
                            super::concat_str(
                                &item.name,
                                " ",
                                if target {
                                    s.common.enabled
                                } else {
                                    s.common.disabled
                                },
                            )
                        }
                        Err(CoreError::AccessDenied) => {
                            let s = velt_core::i18n::strings();
                            if relaunch_elevated_with_args(&takeover_args) {
                                tone = ToastTone::Info;
                                s.app.admin_requested_retry.to_string()
                            } else {
                                s.app.admin_required_modify_startup.to_string()
                            }
                        }
                        Err(e) => super::fmt_err(
                            velt_core::i18n::strings().errors.modify_startup_failed,
                            &e,
                        ),
                    };
                    if tone == ToastTone::Error {
                        (tone, format!("{} · {message}", item.name))
                    } else {
                        (tone, message)
                    }
                });
            } else if let Some(ui) = &mut app.ui {
                ui.show_toast(velt_core::i18n::strings().app.startup_not_found);
            }
        }
        UiAction::AddStartupItem => {
            if let Some(path) = pick_startup_file_dialog(hwnd) {
                let slot = app.pending_services.clone();
                app.run_notice_task(move || {
                    let result = add_startup_item(&path, None);
                    let tone = if result.is_ok() {
                        ToastTone::Success
                    } else {
                        ToastTone::Error
                    };
                    let message = match result {
                        Ok(name) => {
                            if let Ok(mut slot) = slot.lock() {
                                *slot = Some(());
                            }
                            super::concat_str(
                                velt_core::i18n::strings().app.startup_added_prefix,
                                &name,
                                "",
                            )
                        }
                        Err(e) => {
                            super::fmt_err(velt_core::i18n::strings().errors.add_startup_failed, &e)
                        }
                    };
                    if tone == ToastTone::Error {
                        (tone, format!("{} · {message}", path))
                    } else {
                        (tone, message)
                    }
                });
            }
        }
        UiAction::RequestDeleteStartup(id) | UiAction::DeleteStartupItem(id) => {
            let found = app
                .ui
                .as_ref()
                .and_then(|u| u.startups.iter().find(|s| s.id.as_str() == id.as_ref()))
                .cloned();
            if let Some(item) = found {
                if is_protected_startup_item(&item) {
                    if let Some(ui) = &mut app.ui {
                        ui.show_toast(
                            velt_core::i18n::strings()
                                .app
                                .startup_protected_disable_only,
                        );
                    }
                } else if let Some(ui) = &mut app.ui {
                    let is_folder = item.source == StartupSource::StartupFolder;
                    ui.open_delete_startup_confirm(
                        id.clone(),
                        std::sync::Arc::from(item.name.as_str()),
                        is_folder,
                    );
                }
            } else if let Some(ui) = &mut app.ui {
                ui.show_toast(velt_core::i18n::strings().app.startup_not_found);
            }
        }
        UiAction::ConfirmDeleteStartup(id) => {
            if !app
                .ui
                .as_mut()
                .is_some_and(|ui| ui.take_delete_confirmation(action))
            {
                return Some(DispatchFlow::Continue);
            }
            let item = app
                .ui
                .as_ref()
                .and_then(|u| u.startups.iter().find(|s| s.id.as_str() == id.as_ref()))
                .cloned();
            if let Some(item) = item {
                if is_protected_startup_item(&item) {
                    if let Some(ui) = &mut app.ui {
                        ui.show_toast(
                            velt_core::i18n::strings()
                                .app
                                .startup_protected_disable_only,
                        );
                    }
                } else {
                    let takeover_args = format_takeover_args(
                        std::process::id(),
                        get_window_bounds(hwnd),
                        app.ui
                            .as_ref()
                            .map(|u| u.active_tab.nav_index() as u8)
                            .unwrap_or(0),
                        false,
                    );
                    let slot = app.pending_services.clone();
                    app.run_notice_task(move || {
                        let result = remove_startup_item(&item);
                        let mut tone = if result.is_ok() {
                            ToastTone::Success
                        } else {
                            ToastTone::Error
                        };
                        let message = match result {
                            Ok(()) => {
                                if let Ok(mut slot) = slot.lock() {
                                    *slot = Some(());
                                }
                                let s = velt_core::i18n::strings();
                                if item.source == StartupSource::StartupFolder {
                                    super::concat_str(
                                        s.app.startup_recycled_prefix,
                                        &item.name,
                                        s.app.startup_recycled_suffix,
                                    )
                                } else {
                                    super::concat_str(s.app.startup_deleted_prefix, &item.name, "")
                                }
                            }
                            Err(CoreError::AccessDenied) => {
                                let s = velt_core::i18n::strings();
                                if relaunch_elevated_with_args(&takeover_args) {
                                    tone = ToastTone::Info;
                                    s.app.admin_requested_retry.to_string()
                                } else {
                                    s.app.admin_required_delete_startup.to_string()
                                }
                            }
                            Err(CoreError::Win32(1223)) => {
                                tone = ToastTone::Info;
                                velt_core::i18n::strings()
                                    .app
                                    .startup_delete_cancelled
                                    .to_string()
                            }
                            Err(e) => super::fmt_err(
                                velt_core::i18n::strings().errors.delete_startup_failed,
                                &e,
                            ),
                        };
                        if tone == ToastTone::Error {
                            (tone, format!("{} · {message}", item.name))
                        } else {
                            (tone, message)
                        }
                    });
                }
            } else if let Some(ui) = &mut app.ui {
                ui.show_toast(velt_core::i18n::strings().app.startup_not_found);
            }
        }
        UiAction::RequestDeleteService(name) => {
            let exists = app
                .ui
                .as_ref()
                .is_some_and(|u| u.services.iter().any(|s| s.name.as_str() == name.as_ref()));
            if exists {
                if let Some(ui) = &mut app.ui {
                    ui.open_delete_service_confirm(name.clone());
                }
            } else if let Some(ui) = &mut app.ui {
                ui.show_toast(velt_core::i18n::strings().app.service_not_found);
            }
        }
        UiAction::ConfirmDeleteService(name) => {
            if !app
                .ui
                .as_mut()
                .is_some_and(|ui| ui.take_delete_confirmation(action))
            {
                return Some(DispatchFlow::Continue);
            }
            let svc = app
                .ui
                .as_ref()
                .and_then(|u| u.services.iter().find(|s| s.name.as_str() == name.as_ref()))
                .cloned();
            if let Some(svc) = svc {
                let takeover_args = format_takeover_args(
                    std::process::id(),
                    get_window_bounds(hwnd),
                    app.ui
                        .as_ref()
                        .map(|u| u.active_tab.nav_index() as u8)
                        .unwrap_or(0),
                    false,
                );
                let slot = app.pending_services.clone();
                app.run_notice_task(move || {
                    let result = delete_service(&svc.name);
                    let mut tone = if result.is_ok() {
                        ToastTone::Success
                    } else {
                        ToastTone::Error
                    };
                    let message = match result {
                        Ok(()) => {
                            if let Ok(mut slot) = slot.lock() {
                                *slot = Some(());
                            }
                            super::concat_str(
                                velt_core::i18n::strings().app.service_deleted_prefix,
                                &svc.name,
                                "",
                            )
                        }
                        Err(CoreError::AccessDenied) if velt_core::is_elevated() => {
                            velt_core::i18n::strings()
                                .app
                                .service_protected_or_no_perm
                                .to_string()
                        }
                        Err(CoreError::AccessDenied) => {
                            let s = velt_core::i18n::strings();
                            if relaunch_elevated_with_args(&takeover_args) {
                                tone = ToastTone::Info;
                                s.app.admin_requested_retry.to_string()
                            } else {
                                s.app.admin_required_delete_service.to_string()
                            }
                        }
                        Err(e) => super::fmt_err(
                            velt_core::i18n::strings().errors.delete_service_failed,
                            &e,
                        ),
                    };
                    if tone == ToastTone::Error {
                        (tone, format!("{} · {message}", svc.name))
                    } else {
                        (tone, message)
                    }
                });
            } else if let Some(ui) = &mut app.ui {
                ui.show_toast(velt_core::i18n::strings().app.service_not_found);
            }
        }
        UiAction::CancelDeleteConfirm => {
            if let Some(ui) = &mut app.ui {
                ui.cancel_delete_confirm();
            }
        }
        UiAction::OpenStartupLocation(id) => {
            let exe = app
                .ui
                .as_ref()
                .and_then(|u| u.startups.iter().find(|s| s.id.as_str() == id.as_ref()))
                .map(|s| extract_exe_from_cmd(&s.command));
            match exe {
                Some(exe) => {
                    app.run_task(move || {
                        let ok = open_file_location(&exe);
                        let s = velt_core::i18n::strings();
                        (if ok {
                            s.common.located_in_explorer
                        } else {
                            s.app.open_startup_location_failed
                        })
                        .to_owned()
                    });
                }
                None => {
                    if let Some(ui) = &mut app.ui {
                        ui.show_toast(velt_core::i18n::strings().app.startup_not_found);
                    }
                }
            }
        }
        UiAction::CopyStartupCommand(id) => {
            let cmd = app
                .ui
                .as_ref()
                .and_then(|u| u.startups.iter().find(|s| s.id.as_str() == id.as_ref()))
                .map(|s| s.command.clone());
            match cmd {
                Some(cmd) => {
                    let ok = !cmd.is_empty() && app.write_input_clipboard(hwnd, &cmd);
                    if let Some(ui) = &mut app.ui {
                        let s = velt_core::i18n::strings();
                        ui.show_toast(if ok {
                            s.app.copied_startup_cmd
                        } else {
                            s.common.copy_failed
                        });
                    }
                }
                None => {
                    if let Some(ui) = &mut app.ui {
                        ui.show_toast(velt_core::i18n::strings().app.startup_not_found);
                    }
                }
            }
        }
        UiAction::DisconnectSession(sid) => {
            let sid = *sid;
            let Some(session) = app
                .ui
                .as_ref()
                .and_then(|ui| ui.sessions.iter().find(|s| s.session_id == sid).cloned())
            else {
                return Some(DispatchFlow::Continue);
            };
            let slot = app.pending_services.clone();
            app.run_notice_task(move || {
                let result = disconnect_session_for_instance(&session);
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(());
                }
                let s = velt_core::i18n::strings();
                match result {
                    Ok(()) => (
                        ToastTone::Success,
                        super::fmt_u64(s.app.session_disconnected_prefix, sid as u64, ""),
                    ),
                    Err(e) => (
                        ToastTone::Error,
                        super::fmt_err(s.errors.disconnect_session_failed, &e),
                    ),
                }
            });
        }
        UiAction::RequestLogoffSession(sid) => {
            if let Some(ui) = &mut app.ui
                && let Some(session) = ui.sessions.iter().find(|s| s.session_id == *sid)
            {
                ui.open_logoff_confirm(session.clone());
            }
        }
        UiAction::ConfirmLogoffSession(sid) => {
            let Some(session) = app
                .ui
                .as_mut()
                .and_then(|ui| ui.take_logoff_confirmation(*sid))
            else {
                return Some(DispatchFlow::Continue);
            };
            let sid = *sid;
            let slot = app.pending_services.clone();
            app.run_notice_task(move || {
                let result = logoff_session_for_instance(&session);
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(());
                }
                let s = velt_core::i18n::strings();
                match result {
                    Ok(()) => (
                        ToastTone::Success,
                        super::fmt_u64(s.app.session_logged_off_prefix, sid as u64, ""),
                    ),
                    Err(e) => (
                        ToastTone::Error,
                        super::fmt_err(s.errors.logoff_session_failed, &e),
                    ),
                }
            });
        }
        UiAction::SetServiceFilter(filter) => {
            if let Some(ui) = &mut app.ui {
                ui.service_filter = *filter;
                ui.reset_scroll();
            }
        }
        UiAction::StartService(name) => {
            let Some(ui) = &app.ui else {
                return Some(DispatchFlow::Continue);
            };
            if ui.service_start_pending(name)
                || !ui
                    .services
                    .iter()
                    .any(|s| s.name == name.as_ref() && s.status == ServiceStatus::Stopped)
            {
                return Some(DispatchFlow::Continue);
            }
            struct Working(Arc<AtomicBool>);
            impl Drop for Working {
                fn drop(&mut self) {
                    self.0.store(false, Ordering::Release);
                }
            }
            let flag = Arc::new(AtomicBool::new(true));
            let working = Working(flag.clone());
            let key = name.clone();
            let refresh = app.pending_services.clone();
            if app.run_notice_task(move || {
                let _working = working;
                let result = start_service(&key);
                let observed = result
                    .as_ref()
                    .ok()
                    .map(|_| observe_service_start(&key, Duration::from_secs(5)));
                if let Ok(mut slot) = refresh.lock() {
                    *slot = Some(());
                }
                let s = velt_core::i18n::strings();
                let (tone, suffix) = match (result, observed) {
                    (Err(e), _) => {
                        return (
                            ToastTone::Error,
                            super::fmt_err(s.errors.service_action_failed, &e),
                        );
                    }
                    (Ok(()), Some(Ok(ServiceStatus::Running))) => {
                        (ToastTone::Success, s.app.service_started_suffix)
                    }
                    (Ok(()), Some(Ok(ServiceStatus::Stopped | ServiceStatus::StopPending))) => {
                        (ToastTone::Error, s.app.service_start_not_running_suffix)
                    }
                    _ => (ToastTone::Info, s.app.service_start_requested_suffix),
                };
                (tone, super::concat_str(s.app.service_prefix, &key, suffix))
            }) && let Some(ui) = &mut app.ui
            {
                ui.track_service_start(name.clone(), flag);
            }
        }
        UiAction::ToggleService(name) => {
            if app
                .ui
                .as_ref()
                .is_some_and(|ui| ui.service_start_pending(name))
            {
                return Some(DispatchFlow::Continue);
            }
            if app.ui.as_ref().is_some_and(|ui| {
                ui.services
                    .iter()
                    .any(|s| s.name == name.as_ref() && s.status == ServiceStatus::Stopped)
            }) {
                return handle(app, hwnd, &UiAction::StartService(name.clone()));
            }
            if let Some(svc) = app
                .ui
                .as_ref()
                .and_then(|u| u.services.iter().find(|s| s.name.as_str() == name.as_ref()))
                .cloned()
            {
                if matches!(
                    svc.status,
                    ServiceStatus::StartPending | ServiceStatus::StopPending
                ) {
                    return Some(DispatchFlow::Continue);
                }
                let slot = app.pending_services.clone();
                app.run_notice_task(move || {
                    let result = if svc.status == velt_core::ServiceStatus::Running {
                        stop_service(&svc.name)
                    } else {
                        start_service(&svc.name)
                    };
                    if let Ok(mut slot) = slot.lock() {
                        *slot = Some(());
                    }
                    let s = velt_core::i18n::strings();
                    match result {
                        Ok(()) => (
                            if svc.status == velt_core::ServiceStatus::Running {
                                ToastTone::Success
                            } else {
                                ToastTone::Info
                            },
                            super::concat_str(
                                s.app.service_prefix,
                                &svc.name,
                                if svc.status == velt_core::ServiceStatus::Running {
                                    s.app.service_stopped_suffix
                                } else {
                                    s.app.service_start_requested_suffix
                                },
                            ),
                        ),
                        Err(e) => (
                            ToastTone::Error,
                            super::fmt_err(s.errors.service_action_failed, &e),
                        ),
                    }
                });
            } else if let Some(ui) = &mut app.ui {
                ui.show_toast(velt_core::i18n::strings().app.service_not_found);
            }
        }
        UiAction::RestartService(name) => {
            if app
                .ui
                .as_ref()
                .is_some_and(|ui| ui.service_start_pending(name))
            {
                return Some(DispatchFlow::Continue);
            }
            let svc = app
                .ui
                .as_ref()
                .and_then(|u| u.services.iter().find(|s| s.name.as_str() == name.as_ref()))
                .cloned();
            if let Some(svc) = svc {
                if let Some(ui) = &mut app.ui {
                    let s = velt_core::i18n::strings();
                    ui.show_toast(super::concat_str(
                        s.app.service_restarting_prefix,
                        &svc.name,
                        s.app.service_restarting_suffix,
                    ));
                }
                let svc_slot = app.pending_services.clone();
                app.run_notice_task(move || {
                    let s = velt_core::i18n::strings();
                    match restart_service(&svc.name) {
                        Ok(()) => {
                            if let Ok(mut g) = svc_slot.lock() {
                                *g = Some(());
                            }
                            (
                                ToastTone::Info,
                                super::concat_str(s.app.service_restarted_prefix, &svc.name, ""),
                            )
                        }
                        Err(CoreError::AccessDenied) => (
                            ToastTone::Error,
                            s.app.admin_required_restart_service.to_owned(),
                        ),
                        Err(e) => (
                            ToastTone::Error,
                            super::fmt_err(s.errors.restart_service_failed, &e),
                        ),
                    }
                });
            } else if let Some(ui) = &mut app.ui {
                ui.show_toast(velt_core::i18n::strings().app.service_not_found);
            }
        }
        UiAction::CopyStartupName(id) => {
            let name = app
                .ui
                .as_ref()
                .and_then(|u| u.startups.iter().find(|s| s.id.as_str() == id.as_ref()))
                .map(|s| s.name.clone());
            match name {
                Some(name) => {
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
                None => {
                    if let Some(ui) = &mut app.ui {
                        ui.show_toast(velt_core::i18n::strings().app.startup_not_found);
                    }
                }
            }
        }
        UiAction::CopyStartupRow(id) => {
            let detail = app
                .ui
                .as_ref()
                .and_then(|u| u.startups.iter().find(|s| s.id.as_str() == id.as_ref()))
                .map(velt_state::format_startup_row_detail);
            match detail {
                Some(text) => {
                    let ok = app.write_input_clipboard(hwnd, &text);
                    if let Some(ui) = &mut app.ui {
                        let s = velt_core::i18n::strings();
                        ui.show_toast(if ok {
                            s.app.copied_startup_row
                        } else {
                            s.common.copy_failed
                        });
                    }
                }
                None => {
                    if let Some(ui) = &mut app.ui {
                        ui.show_toast(velt_core::i18n::strings().app.startup_not_found);
                    }
                }
            }
        }
        UiAction::CopyServiceName(name) => {
            let svc_name = app
                .ui
                .as_ref()
                .and_then(|u| u.services.iter().find(|s| s.name.as_str() == name.as_ref()))
                .map(|s| s.name.clone());
            match svc_name {
                Some(svc_name) => {
                    let ok = !svc_name.is_empty() && app.write_input_clipboard(hwnd, &svc_name);
                    if let Some(ui) = &mut app.ui {
                        let s = velt_core::i18n::strings();
                        ui.show_toast(if ok {
                            s.app.copied_service_name
                        } else {
                            s.common.copy_failed
                        });
                    }
                }
                None => {
                    if let Some(ui) = &mut app.ui {
                        ui.show_toast(velt_core::i18n::strings().app.service_not_found);
                    }
                }
            }
        }
        UiAction::CopyServiceRow(name) => {
            let detail = app
                .ui
                .as_ref()
                .and_then(|u| u.services.iter().find(|s| s.name.as_str() == name.as_ref()))
                .map(velt_state::format_service_row_detail);
            match detail {
                Some(text) => {
                    let ok = app.write_input_clipboard(hwnd, &text);
                    if let Some(ui) = &mut app.ui {
                        let s = velt_core::i18n::strings();
                        ui.show_toast(if ok {
                            s.app.copied_service_row
                        } else {
                            s.common.copy_failed
                        });
                    }
                }
                None => {
                    if let Some(ui) = &mut app.ui {
                        ui.show_toast(velt_core::i18n::strings().app.service_not_found);
                    }
                }
            }
        }
        _ => return None,
    }
    Some(DispatchFlow::Continue)
}
