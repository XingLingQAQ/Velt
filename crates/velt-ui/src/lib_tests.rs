//! Unit tests for the Velt UI root module (extracted from lib.rs).
//!
//! Tests remain descendants of the crate root so they can use super::*`n//! for white-box assertions without exposing private fields publicly.

#[test]
fn destructive_confirmation_requires_the_matching_pending_target() {
    use super::*;
    let pairs = [
        (
            DeleteConfirmTarget::Service {
                name: "Example".into(),
            },
            UiAction::ConfirmDeleteService("Example".into()),
        ),
        (
            DeleteConfirmTarget::Startup {
                id: "startup".into(),
                name: "Example".into(),
                is_folder: false,
            },
            UiAction::ConfirmDeleteStartup("startup".into()),
        ),
        (
            DeleteConfirmTarget::Logoff {
                session: UserSession {
                    session_id: 7,
                    username: "Example".into(),
                    domain: String::new(),
                    session_name: "Console".into(),
                    state: velt_core::SessionState::Active,
                    logon_time: 100,
                },
            },
            UiAction::ConfirmLogoffSession(7),
        ),
    ];
    for (target, action) in pairs {
        assert!(confirmation_matches(Some(&target), &action));
        assert!(!confirmation_matches(None, &action));
        assert!(!confirmation_matches(
            Some(&target),
            &UiAction::CancelDeleteConfirm
        ));
        assert!(!confirmation_matches(
            Some(&target),
            &UiAction::ConfirmLogoffSession(8)
        ));
    }
}

use super::*;

#[test]
fn network_chart_floor_is_half_a_megabyte_per_second() {
    for peak in [0.0, 0.01, 0.125, 0.25, 0.4] {
        assert_eq!(network_chart_max(peak), 0.5);
    }
    for peak in [0.5, 1.0, 12.5, 1250.0] {
        let max = network_chart_max(peak);
        assert!((max - peak * 1.2).abs() < 0.001);
        assert!(max > peak);
    }
    assert_eq!(0.125 / network_chart_max(0.125), 0.25);
}
use std::sync::Arc;

fn rects_overlap(a: Rect, b: Rect) -> bool {
    let eps = 0.01;
    a.x < b.x + b.w - eps && a.x + a.w > b.x + eps && a.y < b.y + b.h - eps && a.y + a.h > b.y + eps
}

#[path = "lib_tests/context_menu_and_misc.rs"]
mod context_menu_and_misc;
#[path = "lib_tests/history_and_tabs.rs"]
mod history_and_tabs;
#[path = "lib_tests/shell_and_settings.rs"]
mod shell_and_settings;
#[path = "lib_tests/sidebar_and_headers.rs"]
mod sidebar_and_headers;
#[path = "lib_tests/startup_and_drawer.rs"]
mod startup_and_drawer;
