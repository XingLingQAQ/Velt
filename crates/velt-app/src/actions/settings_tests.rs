//! Settings action helper unit tests.
//!
//! Extracted from the parent module to keep production files focused.

use super::{
    ElevatedHelperResult, IFEO_HELPER_EXIT_FOREIGN, IFEO_HELPER_EXIT_OK, IfeoChangeError,
    IfeoRegistration, IfeoRemoveOutcome, apply_autostart_toggle, autostart_toggle_plan,
    change_ifeo_from_settings, normal_startup_error, reconcile_ifeo_toggle,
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
    let result = apply_autostart_toggle(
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
    let result = apply_autostart_toggle(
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
        |_| Err("create failed".into()),
        |value| {
            calls.borrow_mut().push(value);
            Ok(())
        },
    );
    assert_eq!(result, Err("create failed".into()));
    assert_eq!(*calls.borrow(), [false, true]);
}

#[test]
fn autostart_cannot_create_a_duplicate_when_other_removal_is_denied() {
    let result = apply_autostart_toggle(
        true,
        true,
        |_| panic!("must not enable a second startup entry"),
        |_| Err("access denied".into()),
    );
    assert_eq!(result, Err("access denied".into()));
}

#[test]
fn ifeo_toggle_checks_the_result_and_preserves_the_write_error() {
    use IfeoRegistration as R;
    for (target, state) in [(true, R::CurrentVelt), (false, R::Missing)] {
        let report = reconcile_ifeo_toggle(
            target,
            Some(false),
            Ok(IfeoRemoveOutcome::Removed),
            |_| panic!("direct write succeeded"),
            || Ok(state),
        );
        assert_eq!(report.actual, Some(state));
        assert!(report.details.is_none());
    }
    let report = reconcile_ifeo_toggle(
        true,
        Some(false),
        Ok(IfeoRemoveOutcome::Removed),
        |_| unreachable!(),
        || Ok(R::Missing),
    );
    assert!(report.details.unwrap().contains("off (no registration)"));
    for elevated in [Some(true), None] {
        let report = reconcile_ifeo_toggle(
            false,
            elevated,
            Err(CoreError::AccessDenied.into()),
            |_| panic!("must not prompt again"),
            || Ok(R::CurrentVelt),
        );
        assert_eq!(report.actual, Some(R::CurrentVelt));
        let details = report.details.unwrap();
        assert!(details.contains("Task Manager: disable"));
        assert!(details.contains("Registry write: Win32 5"));
        assert!(details.contains(if elevated == Some(true) {
            "Velt elevated: yes"
        } else {
            "Velt elevated: unknown"
        }));
        assert!(details.contains(env!("CARGO_PKG_VERSION")));
    }
}

#[test]
fn ifeo_never_writes_when_initial_state_is_unreadable_or_only_refreshing() {
    for target in [Some(true), None] {
        let report = change_ifeo_from_settings(
            target,
            Some(false),
            || Err(CoreError::AccessDenied),
            |_| panic!("cannot invert an unknown state"),
            |_| panic!("must not elevate for a read"),
        );
        assert_eq!(report.actual, None);
        let details = report.details.unwrap();
        assert!(details.contains("no write attempted"));
        assert!(details.contains("Registry state: unknown (Win32 5)"));
    }
    let refreshed = change_ifeo_from_settings(
        None,
        Some(true),
        || Ok(IfeoRegistration::CurrentVelt),
        |_| panic!("refresh cannot write"),
        |_| panic!("refresh cannot elevate"),
    );
    assert_eq!(refreshed.actual, Some(IfeoRegistration::CurrentVelt));
    assert!(refreshed.details.is_none());

    let already_enabled = change_ifeo_from_settings(
        Some(true),
        Some(true),
        || Ok(IfeoRegistration::CurrentVelt),
        |_| panic!("a stale enable click must not turn off an already enabled setting"),
        |_| panic!("already in the requested state"),
    );
    assert_eq!(already_enabled.actual, Some(IfeoRegistration::CurrentVelt));
}

#[test]
fn autostart_keeps_the_original_error_if_rollback_also_fails() {
    let result = apply_autostart_toggle(
        true,
        true,
        |_| Err("initial write failed".into()),
        |enable| {
            if enable {
                Err("restore failed".into())
            } else {
                Ok(())
            }
        },
    )
    .unwrap_err();
    assert!(result.contains("initial write failed"));
    assert!(result.contains("restore failed"));
}

#[test]
fn ifeo_helper_retains_full_win32_codes_and_verification_stage() {
    use crate::{IFEO_HELPER_VERIFY_WIN32_PREFIX, IFEO_HELPER_WIN32_PREFIX, ifeo_helper_exit};
    assert_eq!(
        ifeo_helper_exit(true, Err(CoreError::Win32(1013).into()), || unreachable!()),
        IFEO_HELPER_WIN32_PREFIX | 1013,
    );
    assert_eq!(
        ifeo_helper_exit(false, Ok(IfeoRemoveOutcome::Removed), || Err(
            CoreError::AccessDenied
        )),
        IFEO_HELPER_VERIFY_WIN32_PREFIX | 5,
    );
}

#[test]
fn ifeo_helper_failure_reports_the_stage_and_original_code() {
    use ElevatedHelperResult as H;
    for (helper, stage) in [
        (H::Cancelled, "Helper launch: UAC cancelled (Win32 1223)"),
        (H::TimedOut, "Helper wait: timed out (WAIT_TIMEOUT 258)"),
        (H::LaunchFailed(2), "Helper launch: Win32 2"),
        (H::LaunchFailed(0), "Helper launch: no Windows error code"),
        (H::WaitFailed(6), "Helper wait: Win32 6"),
        (H::ExitCodeFailed(87), "Helper exit-code query: Win32 87"),
        (H::Exited(17), "Helper exit: 17 (0x00000011)"),
        (
            H::Exited(IFEO_HELPER_EXIT_FOREIGN),
            "Helper write: foreign registration (exit 3)",
        ),
        (
            H::Exited(super::IFEO_HELPER_EXIT_ACCESS_DENIED),
            "Helper write: Win32 5 (exit 4)",
        ),
        (
            H::Exited(super::IFEO_HELPER_EXIT_VERIFY_FAILED),
            "Helper verification: exit 5",
        ),
        (
            H::Exited(super::IFEO_HELPER_VERIFY_WIN32_PREFIX | 5),
            "Helper verification: Win32 5",
        ),
        (
            H::Exited(super::IFEO_HELPER_WIN32_PREFIX | 1013),
            "Helper write: Win32 1013",
        ),
    ] {
        let report = reconcile_ifeo_toggle(
            true,
            Some(false),
            Err(CoreError::AccessDenied.into()),
            |target| {
                assert!(target);
                helper
            },
            || Ok(IfeoRegistration::Other),
        );
        assert_eq!(report.actual, Some(IfeoRegistration::Other));
        let details = report.details.unwrap();
        assert!(details.contains(stage), "{details:?} missing {stage:?}");
        assert!(details.contains("Direct write: Win32 5"));
    }
}

#[test]
fn ifeo_successful_helper_is_not_success_if_readback_is_unknown() {
    let report = reconcile_ifeo_toggle(
        false,
        Some(false),
        Err(CoreError::AccessDenied.into()),
        |enable| {
            assert!(!enable);
            ElevatedHelperResult::Exited(IFEO_HELPER_EXIT_OK)
        },
        || Err(CoreError::AccessDenied),
    );
    assert_eq!(report.actual, None);
    let details = report.details.unwrap();
    assert!(details.contains("Verification after helper exit 0"));
    assert!(details.contains("Registry state: unknown (Win32 5)"));

    let report = reconcile_ifeo_toggle(
        false,
        Some(false),
        Err(CoreError::AccessDenied.into()),
        |_| ElevatedHelperResult::Exited(IFEO_HELPER_EXIT_OK),
        || Ok(IfeoRegistration::Missing),
    );
    assert!(report.details.is_none());
}

#[test]
fn ifeo_failed_readback_is_not_treated_as_a_write_denial() {
    let report = reconcile_ifeo_toggle(
        false,
        Some(false),
        Err(IfeoChangeError::Verify(Some(CoreError::AccessDenied))),
        |_| panic!("a successful write with a failed read must not prompt again"),
        || Err(CoreError::AccessDenied),
    );
    assert_eq!(report.actual, None);
    assert!(
        report
            .details
            .unwrap()
            .contains("Registry verification: Win32 5")
    );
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
