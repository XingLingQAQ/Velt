//! Settings action helper unit tests.
//!
//! Extracted from the parent module to keep production files focused.

use super::{
    ElevatedHelperResult, IFEO_HELPER_EXIT_FOREIGN, IFEO_HELPER_EXIT_OK, IFEO_VERIFY_FAILED_WIN32,
    IfeoRemoveOutcome, apply_autostart_toggle, autostart_toggle_plan, normal_startup_error,
    reconcile_ifeo_toggle,
};
use std::cell::RefCell;
use velt_core::{CoreError, autostart_task::TaskStatus};

#[test]
fn default_run_permission_import_is_opt_in_and_reset_is_plain() {
    use velt_core::{VeltSettings, parse_settings_json, serialize_settings_json};
    let source = VeltSettings {
        default_run_as_admin: true,
        ..Default::default()
    };
    let imported = parse_settings_json(&serialize_settings_json(&source)).unwrap();
    assert!(!super::imported_permission(
        imported.default_run_as_admin,
        false,
        || false
    ));
    assert!(super::imported_permission(
        imported.default_run_as_admin,
        false,
        || true
    ));
    assert!(super::imported_permission(true, true, || panic!(
        "already opted in"
    )));
    let old = parse_settings_json("{}").unwrap();
    assert!(!super::imported_permission(
        old.default_run_as_admin,
        true,
        || panic!("old file")
    ));
    assert!(!VeltSettings::default().default_run_as_admin);
}

#[test]
fn disabling_normal_startup_never_queries_elevated_startup() {
    assert_eq!(
        autostart_toggle_plan(false, || Ok(true), || panic!("must not query scheduler")),
        Ok((false, false)),
    );
}

#[test]
fn enabling_normal_startup_requires_a_known_nonconflicting_elevated_state() {
    assert_eq!(
        autostart_toggle_plan(
            false,
            || Ok(false),
            || Err("query failed 0x80070005".into())
        ),
        Err("query failed 0x80070005".into()),
    );
    for status in [TaskStatus::Foreign, TaskStatus::InvalidConfiguration] {
        assert!(autostart_toggle_plan(false, || Ok(false), || Ok(status)).is_err());
    }
    for status in [TaskStatus::Missing, TaskStatus::Disabled] {
        assert_eq!(
            autostart_toggle_plan(false, || Ok(false), || Ok(status)),
            Ok((true, false))
        );
    }
    assert_eq!(
        autostart_toggle_plan(false, || Ok(false), || Ok(TaskStatus::Enabled)),
        Ok((true, true)),
    );
}

#[test]
fn elevated_toggle_reads_normal_state_only_before_enabling_or_repairing() {
    assert_eq!(
        autostart_toggle_plan(
            true,
            || panic!("must not query registry"),
            || Ok(TaskStatus::Enabled)
        ),
        Ok((false, false)),
    );
    for status in [
        TaskStatus::Missing,
        TaskStatus::Disabled,
        TaskStatus::InvalidConfiguration,
    ] {
        assert_eq!(
            autostart_toggle_plan(true, || Ok(true), || Ok(status)),
            Ok((true, true))
        );
        assert_eq!(
            autostart_toggle_plan(true, || Err("registry denied".into()), || Ok(status)),
            Err("registry denied".into()),
        );
    }
    assert!(autostart_toggle_plan(true, || Ok(false), || Ok(TaskStatus::Foreign)).is_err());
}

#[test]
fn startup_diagnostics_retain_registry_error_codes() {
    assert!(normal_startup_error("读取普通自启", CoreError::AccessDenied).contains("0x80070005"));
    assert!(normal_startup_error("读取普通自启", CoreError::Win32(87)).contains("0x80070057"));
}

#[test]
fn autostart_switch_disables_other_before_enabling_target() {
    let calls = RefCell::new(Vec::new());
    let result: Result<(), ()> = apply_autostart_toggle(
        true,
        true,
        |value| {
            calls.borrow_mut().push(("target", value));
            Ok(())
        },
        |value| {
            calls.borrow_mut().push(("other", value));
            Ok(())
        },
    );
    assert!(result.is_ok());
    assert_eq!(*calls.borrow(), [("other", false), ("target", true)]);
}

#[test]
fn autostart_disable_does_not_enable_the_other_mode() {
    let calls = RefCell::new(Vec::new());
    let result: Result<(), ()> = apply_autostart_toggle(
        false,
        false,
        |value| {
            calls.borrow_mut().push(value);
            Ok(())
        },
        |_| panic!("unrelated startup mode must not change"),
    );
    assert!(result.is_ok());
    assert_eq!(*calls.borrow(), [false]);
}

#[test]
fn autostart_failure_restores_the_previous_mode() {
    let calls = RefCell::new(Vec::new());
    let result = apply_autostart_toggle(
        true,
        true,
        |_| Err("create failed"),
        |value| {
            calls.borrow_mut().push(value);
            Ok(())
        },
    );
    assert_eq!(result, Err("create failed"));
    assert_eq!(*calls.borrow(), [false, true]);
}

#[test]
fn autostart_cannot_create_a_duplicate_when_other_removal_is_denied() {
    let result = apply_autostart_toggle(
        true,
        true,
        |_| panic!("must not enable a second startup entry"),
        |_| Err("access denied"),
    );
    assert_eq!(result, Err("access denied"));
}

#[test]
fn ifeo_toggle_reconciles_direct_write_and_verification_failure() {
    let s = velt_core::i18n::strings();
    let (enabled, msg) = reconcile_ifeo_toggle(
        true,
        Ok(IfeoRemoveOutcome::Removed),
        |_| panic!("direct write succeeded"),
        || true,
    );
    assert!(enabled);
    assert_eq!(msg, s.app.settings_taskmgr_replaced);

    // Write returned Ok, but HKLM readback shows it did not persist (e.g. AV/policy blocked).
    let (enabled, msg) = reconcile_ifeo_toggle(
        true,
        Ok(IfeoRemoveOutcome::Removed),
        |_| panic!("direct write succeeded"),
        || false,
    );
    assert!(!enabled);
    assert_eq!(msg, s.app.settings_taskmgr_verify_failed);

    let (enabled, msg) = reconcile_ifeo_toggle(
        true,
        Err(CoreError::Win32(IFEO_VERIFY_FAILED_WIN32)),
        |_| panic!("verify failure should not re-prompt UAC"),
        || false,
    );
    assert!(!enabled);
    assert_eq!(msg, s.app.settings_taskmgr_verify_failed);
}

#[test]
fn ifeo_toggle_reconciles_elevated_helper_outcomes() {
    let s = velt_core::i18n::strings();
    let (enabled, msg) = reconcile_ifeo_toggle(
        true,
        Err(CoreError::AccessDenied),
        |enable| {
            assert!(enable);
            ElevatedHelperResult::Exited(IFEO_HELPER_EXIT_OK)
        },
        || true,
    );
    assert!(enabled);
    assert_eq!(msg, s.app.settings_taskmgr_replaced);

    let (enabled, msg) = reconcile_ifeo_toggle(
        true,
        Err(CoreError::AccessDenied),
        |_| ElevatedHelperResult::Exited(IFEO_HELPER_EXIT_OK),
        || false,
    );
    assert!(!enabled);
    assert_eq!(msg, s.app.settings_taskmgr_verify_failed);

    let (enabled, msg) = reconcile_ifeo_toggle(
        true,
        Err(CoreError::AccessDenied),
        |_| ElevatedHelperResult::Cancelled,
        || false,
    );
    assert!(!enabled);
    assert_eq!(msg, s.app.settings_taskmgr_uac_cancelled);

    let (enabled, msg) = reconcile_ifeo_toggle(
        true,
        Err(CoreError::AccessDenied),
        |_| ElevatedHelperResult::TimedOut,
        || false,
    );
    assert!(!enabled);
    assert_eq!(msg, s.app.settings_taskmgr_timed_out);

    let (enabled, msg) = reconcile_ifeo_toggle(
        true,
        Err(CoreError::AccessDenied),
        |_| ElevatedHelperResult::Exited(IFEO_HELPER_EXIT_FOREIGN),
        || false,
    );
    assert!(!enabled);
    assert_eq!(msg, s.app.settings_taskmgr_foreign_close_first);

    let (enabled, msg) = reconcile_ifeo_toggle(
        false,
        Err(CoreError::AccessDenied),
        |enable| {
            assert!(!enable);
            ElevatedHelperResult::Exited(IFEO_HELPER_EXIT_OK)
        },
        || false,
    );
    assert!(!enabled);
    assert_eq!(msg, s.app.settings_taskmgr_restored);
}

#[test]
fn set_widget_net_speed_order_propagates_to_settings_ui_and_widget_configs() {
    use super::apply_widget_net_speed_order;
    use crate::{pill_cfg_from_settings, taskbar_cfg_from_settings};
    use velt_core::{NetSpeedOrder, VeltSettings};
    use velt_ui::VeltUi;

    let mut settings = VeltSettings::default();
    let mut ui = VeltUi::new(96).expect("ui init");

    apply_widget_net_speed_order(&mut settings, Some(&mut ui), NetSpeedOrder::DownloadTop);
    assert_eq!(settings.widget_net_speed_order, NetSpeedOrder::DownloadTop);
    assert_eq!(ui.widget_net_speed_order, NetSpeedOrder::DownloadTop);
    assert_eq!(
        pill_cfg_from_settings(&settings).net_speed_order,
        NetSpeedOrder::DownloadTop
    );
    assert_eq!(
        taskbar_cfg_from_settings(&settings, false, true).net_speed_order,
        NetSpeedOrder::DownloadTop
    );

    apply_widget_net_speed_order(&mut settings, Some(&mut ui), NetSpeedOrder::UploadTop);
    assert_eq!(settings.widget_net_speed_order, NetSpeedOrder::UploadTop);
    assert_eq!(ui.widget_net_speed_order, NetSpeedOrder::UploadTop);
    assert_eq!(
        pill_cfg_from_settings(&settings).net_speed_order,
        NetSpeedOrder::UploadTop
    );
    assert_eq!(
        taskbar_cfg_from_settings(&settings, true, false).net_speed_order,
        NetSpeedOrder::UploadTop
    );
}
