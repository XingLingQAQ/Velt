//! Settings parsing, defaults and persistence unit tests.
//!
//! Extracted from the parent module to keep production files focused.

use super::*;

#[test]
fn defaults_enable_passive_visibility_without_automatic_system_changes() {
    let s = VeltSettings::default();
    assert!(s.proc_col_status && s.proc_col_gpu && s.proc_col_disk && s.proc_col_net);
    assert_eq!(s.tray_icon_style, TrayIconStyle::Sparkline);
    assert!(s.hover_pause_sort && s.leak_detection_enabled);
    assert!(s.hardware_acceleration && s.trim_on_tray_hide && s.auto_check_update);
    assert_eq!(s.floating_pill_metrics, MonitorMetrics::DEFAULT_FLOATING);
    assert_eq!(s.taskbar_display_metrics, MonitorMetrics::DEFAULT_TASKBAR);
    assert!(s.floating_pill_show_bars);
    assert!(s.floating_pill_snap_edge && s.floating_pill_auto_hide_fullscreen);
    assert!(s.taskbar_display_auto_hide_fullscreen);
    assert!(!s.launch_at_startup && !s.auto_update);
    assert!(!s.default_run_as_admin);
    assert!(!s.floating_pill_enabled && !s.taskbar_display_enabled && !s.always_on_top);
    assert!(!s.floating_pill_locked && !s.pill_click_through);
    assert!(!s.cpu_use_utility && !s.proc_col_threads && !s.theme_dark && !s.theme_follow_system);
    assert_eq!(s.proc_extra_cols, 0);
    assert_eq!(s.auto_clean_mem_threshold, None);
    assert_eq!(s.auto_clean_interval_mins, None);
    assert_eq!(s.mem_clean_targets, MemoryCleanTargets::gentle());
    assert_eq!(s.sample_interval_ms, 1000);
    assert_eq!(s.close_behavior, CloseBehavior::Ask);
}

#[test]
fn missing_display_preferences_use_defaults_but_saved_choices_win() {
    let defaults = VeltSettings::default();
    assert_eq!(
        parse_settings("{}"),
        VeltSettings {
            onboarding_completed: true,
            ..defaults.clone()
        }
    );
    let legacy = parse_settings(r#"{"theme_dark": true}"#);
    assert!(legacy.proc_col_gpu && legacy.proc_col_net && legacy.theme_dark);
    assert!(!legacy.theme_follow_system);
    assert_eq!(parse_apps_use_light_theme(0), Some(true));
    assert_eq!(parse_apps_use_light_theme(1), Some(false));
    assert_eq!(parse_apps_use_light_theme(2), None);
    assert!(legacy.effective_theme_dark(Some(false)));
    // New configs default cpu_use_utility to false (% Processor Time), while explicit true/false in saved JSON is preserved.
    assert!(!legacy.cpu_use_utility);
    let explicit_false = parse_settings(r#"{"cpu_use_utility": false}"#);
    assert!(!explicit_false.cpu_use_utility);
    let explicit_true = parse_settings(r#"{"cpu_use_utility": true}"#);
    assert!(explicit_true.cpu_use_utility);
    let follow = parse_settings(r#"{"theme_dark": false, "theme_follow_system": true}"#);
    assert!(follow.theme_follow_system);
    assert!(follow.effective_theme_dark(Some(true)));
    assert!(!follow.effective_theme_dark(Some(false)));
    assert!(!follow.effective_theme_dark(None));
    assert_eq!(legacy.tray_icon_style, defaults.tray_icon_style);

    for raw in [
        r#"{"proc_col_gpu": false, "proc_col_net": false, "tray_icon_style": "app_icon"}"#,
        r#"{"proc_col_gpu": false, "proc_col_net": false, "tray_icon_style": 0}"#,
    ] {
        let saved = parse_settings(raw);
        assert!(!saved.proc_col_gpu && !saved.proc_col_net);
        assert_eq!(saved.tray_icon_style, TrayIconStyle::AppIcon);
        assert_eq!(parse_settings(&serialize_settings(&saved)), saved);
    }
    let partial = parse_settings(r#"{"proc_col_gpu": false}"#);
    assert!(!partial.proc_col_gpu && partial.proc_col_net);
}

#[test]
fn hotkey_settings_default_and_invalid_values_are_disabled() {
    for raw in [
        "{}",
        r#"{"memory_clean_hotkey": null}"#,
        r#"{"memory_clean_hotkey": 77}"#,
        r#"{"memory_clean_hotkey": -1}"#,
        r#"{"memory_clean_hotkey": 4294967295}"#,
    ] {
        assert_eq!(parse_settings(raw).memory_clean_hotkey, None);
    }
    let parsed = parse_settings(r#"{"memory_clean_hotkey": 845}"#);
    assert_eq!(parsed.memory_clean_hotkey, HotkeyConfig::new(3, 0x4D));
    assert_eq!(parse_settings(&serialize_settings(&parsed)), parsed);
}

#[test]
fn sidebar_and_taskbar_monitor_state_clamp_and_round_trip() {
    let settings = VeltSettings {
        sidebar_state: 2,
        taskbar_display_monitor: 3,
        ..VeltSettings::default()
    };
    assert_eq!(parse_settings(&serialize_settings(&settings)), settings);
    assert_eq!(parse_settings("{}").sidebar_state, 0);
    assert_eq!(parse_settings(r#"{"sidebar_state":9}"#).sidebar_state, 0);
    assert_eq!(parse_settings("{}").taskbar_display_monitor, 0);
    assert_eq!(
        parse_settings(r#"{"taskbar_display_monitor":9}"#).taskbar_display_monitor,
        0
    );
}

#[test]
fn escape_close_defaults_and_saved_choices() {
    assert!(parse_settings("{}").esc_closes_window);
    for enabled in [false, true] {
        let settings = VeltSettings {
            esc_closes_window: enabled,
            ..VeltSettings::default()
        };
        assert_eq!(parse_settings(&serialize_settings(&settings)), settings);
    }
}

#[test]
fn startup_values_are_owned_by_full_executable_path() {
    let exe = std::path::Path::new(r"C:\Apps\Velt\velt.exe");
    assert!(startup_command_matches(
        r#""C:\Apps\Velt\velt.exe" --no-elevate"#,
        exe
    ));
    assert!(startup_command_matches(
        r#""c:\apps\velt\VELT.EXE" --minimized"#,
        exe
    ));
    assert!(needs_run_at_startup_sync(
        "Velt",
        r#""C:\Apps\Velt\velt.exe" --no-elevate"#,
        exe
    ));
    assert!(needs_run_at_startup_sync(
        "Velt",
        r#""C:\Apps\Velt\velt.exe""#,
        exe
    ));
    assert!(needs_run_at_startup_sync(
        "Pulse",
        r#""C:\Apps\Velt\velt.exe" --no-elevate --minimized"#,
        exe
    ));
    assert!(!needs_run_at_startup_sync(
        "Velt",
        r#""C:\Apps\Velt\velt.exe" --no-elevate --minimized"#,
        exe
    ));
    assert!(!needs_run_at_startup_sync(
        "Velt",
        r#""D:\Other\velt.exe""#,
        exe
    ));
    for command in [
        r#""D:\Other\velt.exe""#,
        r#""C:\Apps\Velt\velt.exe" --other"#,
        "velt.exe",
    ] {
        assert!(!startup_command_matches(command, exe));
    }
}

#[test]
fn default_run_permission_requires_unambiguous_explicit_consent() {
    for input in [
        "{}",
        r#"{"launch_at_startup":true}"#,
        r#"{"default_run_as_admin":"true"}"#,
        r#"{"default_run_as_admin":1}"#,
        r#"{"default_run_as_admin":true,}"#,
        r#"{"default_run_as_admin":true,"broken":}"#,
        r#"{"default_run_as_admin":true,"default_run_as_admin":false}"#,
        r#"{"default_run_as_admin":true,"default_run_as_admi\u006e":true}"#,
        r#"{"default_run_as_admin":trueX}"#,
        r#"{"nested":{"default_run_as_admin":true}}"#,
        r#"{"other":"\"default_run_as_admin\":true"}"#,
        r#"{"default_run_as_admin":true}{}"#,
    ] {
        assert!(
            !parse_settings_json(input).unwrap().default_run_as_admin,
            "{input}"
        );
    }
    let enabled = parse_settings_json(r#"{ "default_run_as_admin" : true }"#).unwrap();
    assert!(enabled.default_run_as_admin);
    let mut settings = enabled;
    // The legacy name-list parser trims the ends; keep escapes inside the item.
    settings.leak_ignored_processes = vec!["转义，\"\\\nexample.exe".into()];
    let saved = serialize_settings_json(&settings);
    assert_eq!(parse_settings_json(&saved), Some(settings));
    assert!(!VeltSettings::default().default_run_as_admin);
}

#[test]
fn default_run_permission_excludes_unmarked_legacy_login() {
    let exe = std::path::Path::new(r"C:\Apps\Velt\velt.exe");
    assert!(unmarked_login_command(r#""C:\Apps\Velt\velt.exe""#, exe));
    assert!(unmarked_login_command(r"c:\apps\velt\velt.exe", exe));
    assert!(!unmarked_login_command(
        r#""C:\Apps\Velt\velt.exe" --no-elevate --minimized"#,
        exe
    ));
    assert!(!unmarked_login_command(r"C:\Other\velt.exe", exe));
}

#[test]
fn settings_round_trip_serialization_and_parsing() {
    let s = VeltSettings {
        auto_clean_mem_threshold: Some(75),
        auto_clean_interval_mins: Some(30),
        mem_clean_targets: MemoryCleanTargets::deep(),
        floating_pill_enabled: true,
        floating_pill_metrics: MonitorMetrics::from_bits(METRIC_CPU | METRIC_NET | METRIC_DISK),
        floating_pill_locked: true,
        floating_pill_pos: Some((1240, 24)),
        floating_pill_style: 3,
        floating_pill_surface: PillSurface::CarbonDark,
        floating_pill_opacity: 82,
        floating_pill_show_bars: false,
        floating_pill_dblclick: PillDoubleClickAction::CleanMemory,
        floating_pill_snap_edge: false,
        floating_pill_auto_hide_fullscreen: false,
        pill_click_through: true,
        taskbar_display_enabled: true,
        taskbar_display_metrics: MonitorMetrics::from_bits(METRIC_MEM | METRIC_GPU | METRIC_DISK),
        taskbar_layout_mode: TaskbarLayoutMode::DualRow,
        taskbar_display_side: TaskbarDockSide::Center,
        taskbar_display_monitor: 2,
        taskbar_show_tray_preview: true,
        taskbar_display_auto_hide_fullscreen: false,
        taskbar_font_scale_pct: 130,
        widget_net_speed_order: NetSpeedOrder::DownloadTop,
        widget_metric_order: WidgetMetricOrder::normalize(&[
            WidgetMetric::Network,
            WidgetMetric::Cpu,
            WidgetMetric::Memory,
        ]),
        widget_density: WidgetDensity::Compact,
        widget_show_labels: false,
        launch_at_startup: true,
        close_behavior: CloseBehavior::Exit,
        esc_closes_window: false,
        toggle_window_hotkey: HotkeyConfig::new(6, 0x56),
        toggle_pill_hotkey: HotkeyConfig::new(6, 0x46),
        memory_clean_hotkey: HotkeyConfig::new(3, 0x4D),
        hunter_hotkey: HotkeyConfig::new(6, 0x48),
        always_on_top: true,
        default_run_as_admin: true,
        default_tab: 7,
        tray_icon_style: TrayIconStyle::Number,
        theme_dark: true,
        theme_follow_system: true,
        accent_color: 6,
        custom_accent_hex: Some(0x3B82F6),
        theme_id: "fluent".to_owned(),
        sidebar_state: 2,
        row_density: 0,
        font_scale_pct: 110,
        sample_interval_ms: 500,
        auto_check_update: false,
        auto_update: true,
        skipped_version: Some("v0.2.9".to_owned()),
        last_update_check: Some(1_765_504_242),
        selected_net_adapter_luid: Some(0x0006_0000_0001_0000),
        cpu_use_utility: true,
        leak_detection_enabled: false,
        cpu_alert_threshold: 70,
        mem_alert_threshold: 75,
        fullscreen_throttle_sampling: false,
        fullscreen_silence_alerts: false,
        leak_ignored_processes: vec!["chrome.exe".to_owned(), "node.exe".to_owned()],
        hover_pause_sort: false,
        proc_col_status: false,
        proc_col_gpu: true,
        proc_col_disk: false,
        proc_col_net: true,
        proc_col_threads: true,
        proc_extra_cols: EXTRA_COL_RUNTIME | EXTRA_COL_COMMAND_LINE | EXTRA_COL_POWER_USAGE,
        byte_unit: ByteUnit::BinaryIec,
        trim_on_tray_hide: false,
        hardware_acceleration: false,
        language: Language::EnUs,
        onboarding_completed: true,
    };
    let raw = serialize_settings(&s);
    assert_eq!(parse_settings(&raw), s);

    let def = VeltSettings::default();
    assert_eq!(parse_settings(&serialize_settings(&def)), def);
    assert_eq!(
        parse_settings("{}"),
        VeltSettings {
            onboarding_completed: true,
            ..def
        }
    );
    #[cfg(feature = "plus")]
    assert_eq!(parse_settings(r#"{"default_tab": 8}"#).default_tab, 8);
    #[cfg(not(feature = "plus"))]
    assert_eq!(parse_settings(r#"{"default_tab": 8}"#).default_tab, 0);
    assert_eq!(parse_settings(r#"{"default_tab": 99}"#).default_tab, 0);
}

#[test]
fn parser_handles_whitespace_before_colon_and_escaped_string_arrays() {
    let raw = r#"{
            "theme_dark"  :  true,
            "accent_color" : 6,
            "custom_accent_hex" : 11141375,
            "leak_ignored_processes" : [ "foo \"bar\".exe", "C:\\Tools\\app.exe" ]
        }"#;
    let parsed = parse_settings(raw);
    assert!(parsed.theme_dark);
    assert_eq!(parsed.accent_color, 6);
    assert_eq!(parsed.custom_accent_hex, Some(0xAA00FF));
    assert_eq!(
        parsed.leak_ignored_processes,
        vec!["foo \"bar\".exe".to_owned(), r"C:\Tools\app.exe".to_owned()]
    );
    assert!(
        parse_string_array(
            r#"{"leak_ignored_processes": ["unterminated""#,
            "leak_ignored_processes"
        )
        .is_none()
    );
}

#[test]
fn load_settings_checked_distinguishes_loaded_missing_and_error() {
    let dir = std::env::temp_dir().join(format!("velt_settings_checked_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let missing = dir.join("missing.json");
    assert!(matches!(
        load_settings_checked_from(&missing),
        SettingsLoadOutcome::Missing(_)
    ));

    let corrupt = dir.join("corrupt.json");
    std::fs::write(&corrupt, "{ truncated").unwrap();
    assert!(matches!(
        load_settings_checked_from(&corrupt),
        SettingsLoadOutcome::LoadError(_)
    ));

    let valid = dir.join("valid.json");
    let expected = VeltSettings {
        accent_color: 6,
        custom_accent_hex: Some(0x123456),
        ..VeltSettings::default()
    };
    save_settings_to(&valid, &expected).unwrap();
    assert_eq!(
        load_settings_checked_from(&valid),
        SettingsLoadOutcome::Loaded(expected)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settings_file_save_and_load_round_trip_preserves_all_fields() {
    let dir = std::env::temp_dir().join(format!("velt_settings_test_{}", std::process::id()));
    let path = dir.join("settings.json");
    let _ = std::fs::remove_dir_all(&dir);

    let custom = VeltSettings {
        theme_id: "fluent".to_owned(),
        sidebar_state: 1,
        auto_clean_mem_threshold: Some(85),
        auto_clean_interval_mins: Some(60),
        mem_clean_targets: MemoryCleanTargets {
            working_sets: true,
            low_priority_standby: false,
            standby_list: true,
            combine_pages: true,
            system_file_cache: false,
            modified_page_list: true,
        },
        floating_pill_enabled: true,
        floating_pill_metrics: MonitorMetrics::from_bits(METRIC_MEM | METRIC_GPU),
        floating_pill_locked: true,
        floating_pill_pos: Some((-320, 480)),
        floating_pill_style: 2,
        floating_pill_surface: PillSurface::Frosted,
        floating_pill_opacity: 72,
        floating_pill_show_bars: false,
        floating_pill_dblclick: PillDoubleClickAction::CycleStyle,
        floating_pill_snap_edge: false,
        floating_pill_auto_hide_fullscreen: false,
        pill_click_through: true,
        taskbar_display_enabled: true,
        taskbar_display_metrics: MonitorMetrics::from_bits(METRIC_CPU | METRIC_NET | METRIC_DISK),
        taskbar_layout_mode: TaskbarLayoutMode::SplitDual,
        taskbar_display_side: TaskbarDockSide::Right,
        taskbar_display_monitor: 1,
        taskbar_show_tray_preview: false,
        taskbar_display_auto_hide_fullscreen: false,
        taskbar_font_scale_pct: 150,
        widget_net_speed_order: NetSpeedOrder::DownloadTop,
        widget_metric_order: WidgetMetricOrder::normalize(&[
            WidgetMetric::Gpu,
            WidgetMetric::Memory,
            WidgetMetric::Network,
        ]),
        widget_density: WidgetDensity::Comfortable,
        widget_show_labels: false,
        launch_at_startup: true,
        close_behavior: CloseBehavior::MinimizeToTray,
        esc_closes_window: false,
        toggle_window_hotkey: None,
        toggle_pill_hotkey: HotkeyConfig::new(3, 0x50),
        memory_clean_hotkey: HotkeyConfig::new(6, 0x76),
        hunter_hotkey: None,
        always_on_top: true,
        default_run_as_admin: true,
        default_tab: 7,
        tray_icon_style: TrayIconStyle::Sparkline,
        theme_dark: true,
        theme_follow_system: false,
        accent_color: 2,
        custom_accent_hex: None,
        row_density: 2,
        font_scale_pct: 95,
        sample_interval_ms: 2000,
        auto_check_update: false,
        auto_update: true,
        skipped_version: None,
        last_update_check: Some(1_765_500_000),
        selected_net_adapter_luid: Some(123456789),
        cpu_use_utility: true,
        leak_detection_enabled: false,
        cpu_alert_threshold: 95,
        mem_alert_threshold: 90,
        fullscreen_throttle_sampling: true,
        fullscreen_silence_alerts: false,
        leak_ignored_processes: vec!["foo.exe".to_owned()],
        hover_pause_sort: false,
        proc_col_status: false,
        proc_col_gpu: true,
        proc_col_disk: false,
        proc_col_net: true,
        proc_col_threads: true,
        proc_extra_cols: EXTRA_COL_ALL_MASK,
        byte_unit: ByteUnit::DecimalSi,
        trim_on_tray_hide: false,
        hardware_acceleration: false,
        language: Language::ZhCn,
        onboarding_completed: true,
    };

    save_settings_to(&path, &custom).expect("save settings");
    let loaded = load_settings_from(&path);
    assert_eq!(loaded, custom);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn legacy_dock_to_taskbar_migrates_seamlessly_to_independent_taskbar_display() {
    let legacy_docked = parse_settings(
        r#"{
              "floating_pill_enabled": true,
              "dock_to_taskbar": true,
              "pill_taskbar_side": "right",
              "floating_pill_show_cpu": true,
              "floating_pill_show_mem": false,
              "floating_pill_show_net": true,
              "floating_pill_show_gpu": false,
              "floating_pill_auto_hide_fullscreen": false
            }"#,
    );
    assert!(!legacy_docked.floating_pill_enabled);
    assert!(legacy_docked.taskbar_display_enabled);
    assert_eq!(legacy_docked.taskbar_display_side, TaskbarDockSide::Right);
    assert!(!legacy_docked.taskbar_display_auto_hide_fullscreen);
    assert_eq!(
        legacy_docked.taskbar_display_metrics,
        MonitorMetrics::from_bits(METRIC_CPU | METRIC_NET)
    );
    assert_eq!(
        legacy_docked.floating_pill_metrics,
        MonitorMetrics::from_bits(METRIC_CPU | METRIC_NET)
    );

    let legacy_floating = parse_settings(
        r#"{
              "floating_pill_enabled": true,
              "dock_to_taskbar": false,
              "floating_pill_show_cpu": true,
              "floating_pill_show_mem": true,
              "floating_pill_show_net": false,
              "floating_pill_show_gpu": true
            }"#,
    );
    assert!(legacy_floating.floating_pill_enabled);
    assert!(!legacy_floating.taskbar_display_enabled);
    assert_eq!(
        legacy_floating.floating_pill_metrics,
        MonitorMetrics::from_bits(METRIC_CPU | METRIC_MEM | METRIC_GPU)
    );
    assert_eq!(
        legacy_floating.taskbar_display_metrics,
        MonitorMetrics::DEFAULT_TASKBAR
    );

    let legacy_docked_but_off = parse_settings(
        r#"{
              "floating_pill_enabled": false,
              "dock_to_taskbar": true
            }"#,
    );
    assert!(!legacy_docked_but_off.floating_pill_enabled);
    assert!(!legacy_docked_but_off.taskbar_display_enabled);
}

#[test]
fn floating_and_taskbar_metrics_stay_independent_when_both_enabled() {
    let mut s = VeltSettings {
        floating_pill_enabled: true,
        taskbar_display_enabled: true,
        floating_pill_metrics: MonitorMetrics::from_bits(METRIC_CPU | METRIC_GPU),
        taskbar_display_metrics: MonitorMetrics::from_bits(METRIC_NET | METRIC_DISK),
        ..VeltSettings::default()
    };
    s.floating_pill_metrics.toggle(METRIC_DISK);
    assert!(s.floating_pill_metrics.has(METRIC_DISK));
    assert!(!s.taskbar_display_metrics.has(METRIC_CPU));
    assert_eq!(parse_settings(&serialize_settings(&s)), s);
}

#[test]
fn settings_replace_atomically_and_report_blocked_destinations() -> std::io::Result<()> {
    let dir = std::env::temp_dir().join(format!("velt-settings-atomic-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("settings.json");
    let first = VeltSettings::default();
    assert!(save_settings_to(&path, &first).is_ok());
    let next = VeltSettings {
        theme_dark: !first.theme_dark,
        ..first
    };
    assert!(save_settings_to(&path, &next).is_ok());
    assert_eq!(load_settings_from(&path), next);
    let blocked = dir.join("blocked.json");
    std::fs::create_dir_all(&blocked)?;
    assert!(save_settings_to(&blocked, &next).is_err());
    assert_eq!(std::fs::read_dir(&dir)?.count(), 2);
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn close_behavior_three_state_round_trip_and_legacy_fallback() {
    for behavior in [
        CloseBehavior::Ask,
        CloseBehavior::MinimizeToTray,
        CloseBehavior::Exit,
    ] {
        let s = VeltSettings {
            close_behavior: behavior,
            ..VeltSettings::default()
        };
        let raw = serialize_settings(&s);
        assert_eq!(parse_settings(&raw).close_behavior, behavior);
    }

    assert_eq!(
        parse_settings(r#"{"close_to_tray": true}"#).close_behavior,
        CloseBehavior::Ask
    );
    assert_eq!(
        parse_settings(r#"{"close_to_tray": false}"#).close_behavior,
        CloseBehavior::Ask
    );
    assert_eq!(
        parse_settings(r#"{"minimize_to_tray": true}"#).close_behavior,
        CloseBehavior::Ask
    );
    assert_eq!(
        parse_settings(r#"{"minimize_to_tray": false}"#).close_behavior,
        CloseBehavior::Ask
    );
    assert_eq!(
        parse_settings(r#"{"close_to_tray": true, "close_behavior": "exit"}"#).close_behavior,
        CloseBehavior::Exit
    );
    assert_eq!(VeltSettings::default().close_behavior, CloseBehavior::Ask);
}

#[test]
fn update_policy_and_update_metadata_round_trip() {
    let mut s = VeltSettings::default();
    assert_eq!(s.effective_update_policy(), UpdatePolicy::Notify);
    assert_eq!(s.skipped_version, None);
    assert_eq!(s.last_update_check, None);

    s.set_update_policy(UpdatePolicy::Auto);
    assert!(s.auto_check_update && s.auto_update);
    assert_eq!(s.effective_update_policy(), UpdatePolicy::Auto);

    s.set_update_policy(UpdatePolicy::Manual);
    assert!(!s.auto_check_update && !s.auto_update);
    assert_eq!(s.effective_update_policy(), UpdatePolicy::Manual);

    // Legacy combination where auto_update=true but auto_check_update=false still resolves to Auto
    s.auto_update = true;
    assert_eq!(s.effective_update_policy(), UpdatePolicy::Auto);

    s.skipped_version = Some("v0.2.9-rc\"1\\beta".to_owned());
    s.last_update_check = Some(1_765_504_242);
    let raw = serialize_settings(&s);
    let parsed = parse_settings(&raw);
    assert_eq!(
        parsed.skipped_version.as_deref(),
        Some("v0.2.9-rc\"1\\beta")
    );
    assert_eq!(parsed.last_update_check, Some(1_765_504_242));
}

#[test]
fn migrates_legacy_pulse_data_dir_when_velt_dir_missing() {
    let root = std::env::temp_dir().join(format!("velt_migrate_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let legacy = root.join("Pulse");
    let velt = root.join("Velt");
    std::fs::create_dir_all(&legacy).unwrap();
    std::fs::write(legacy.join("settings.json"), r#"{"theme_dark": true}"#).unwrap();

    migrate_legacy_data_dir(&velt, &legacy);

    assert!(velt.join("settings.json").is_file());
    assert_eq!(
        std::fs::read_to_string(velt.join("settings.json")).unwrap(),
        r#"{"theme_dark": true}"#
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn reset_proc_columns_restores_defaults() {
    let mut s = VeltSettings {
        proc_col_status: false,
        proc_col_gpu: false,
        proc_col_disk: false,
        proc_col_net: false,
        proc_col_threads: true,
        proc_extra_cols: EXTRA_COL_ALL_MASK,
        ..VeltSettings::default()
    };
    s.reset_proc_columns();
    assert!(s.proc_col_status);
    assert!(s.proc_col_gpu);
    assert!(s.proc_col_disk);
    assert!(s.proc_col_net);
    assert!(!s.proc_col_threads);
    assert_eq!(s.proc_extra_cols, 0);
}

#[test]
fn tray_icon_style_and_pill_click_through_persist_across_round_trip() {
    for style in [
        TrayIconStyle::AppIcon,
        TrayIconStyle::Sparkline,
        TrayIconStyle::Bar,
        TrayIconStyle::Number,
    ] {
        let s = VeltSettings {
            tray_icon_style: style,
            pill_click_through: style != TrayIconStyle::AppIcon,
            ..VeltSettings::default()
        };
        let raw = serialize_settings(&s);
        let parsed = parse_settings(&raw);
        assert_eq!(parsed.tray_icon_style, style);
        assert_eq!(parsed.pill_click_through, s.pill_click_through);
    }
    assert_eq!(
        parse_settings(r#"{"tray_icon_style": 0}"#).tray_icon_style,
        TrayIconStyle::AppIcon
    );
    assert_eq!(
        parse_settings(r#"{"tray_icon_style": 1}"#).tray_icon_style,
        TrayIconStyle::Bar
    );
    assert_eq!(
        parse_settings(r#"{"tray_icon_style": 2}"#).tray_icon_style,
        TrayIconStyle::Number
    );
}

#[test]
fn language_and_onboarding_settings_roundtrip_and_upgrade_defaults() {
    let fresh = VeltSettings::default();
    assert_eq!(fresh.language, Language::Auto);
    assert!(!fresh.onboarding_completed);

    // Missing file => fresh user => onboarding_completed == false.
    let tmp_missing = std::env::temp_dir().join("velt_test_missing_onboarding_settings.json");
    let _ = std::fs::remove_file(&tmp_missing);
    let outcome = load_settings_checked_from(&tmp_missing);
    assert!(matches!(outcome, SettingsLoadOutcome::Missing(_)));
    assert!(!outcome.into_settings().onboarding_completed);

    // Existing v0.3.0 file without `onboarding_completed` => upgraded user => true.
    let legacy = parse_settings(r#"{"theme_dark": true}"#);
    assert_eq!(legacy.language, Language::Auto);
    assert!(legacy.onboarding_completed);

    // Explicit false is preserved.
    let explicit_false = parse_settings(r#"{"onboarding_completed": false}"#);
    assert!(!explicit_false.onboarding_completed);

    // Language serialization, deserialization, and unknown fallback.
    for (lang, expected_code) in [
        (Language::Auto, "auto"),
        (Language::ZhCn, "zh-CN"),
        (Language::EnUs, "en-US"),
    ] {
        let s = VeltSettings {
            language: lang,
            onboarding_completed: lang != Language::Auto,
            ..VeltSettings::default()
        };
        let json = serialize_settings(&s);
        assert!(json.contains(&format!("\"language\": \"{expected_code}\"")));
        let parsed = parse_settings(&json);
        assert_eq!(parsed.language, lang);
        assert_eq!(parsed.onboarding_completed, s.onboarding_completed);
    }
    assert_eq!(
        parse_settings(r#"{"language": "xx-YY"}"#).language,
        Language::Auto
    );
}

#[test]
fn widget_customization_defaults_roundtrip_and_normalization() {
    let def = VeltSettings::default();
    assert_eq!(def.widget_net_speed_order, NetSpeedOrder::UploadTop);
    assert_eq!(def.widget_density, WidgetDensity::Standard);
    assert!(def.widget_show_labels);
    assert_eq!(def.widget_metric_order, WidgetMetricOrder::default());

    // Legacy settings.json without new keys cleanly deserializes to defaults.
    let legacy = parse_settings(r#"{"floating_pill_enabled": true, "floating_pill_opacity": 85}"#);
    assert_eq!(legacy.widget_net_speed_order, NetSpeedOrder::UploadTop);
    assert_eq!(legacy.widget_density, WidgetDensity::Standard);
    assert!(legacy.widget_show_labels);
    assert_eq!(legacy.widget_metric_order, WidgetMetricOrder::default());
    assert_eq!(legacy.floating_pill_opacity, 85);

    // Full roundtrip with custom order, DownloadTop, Compact, labels off.
    let custom_order = WidgetMetricOrder::normalize(&[
        WidgetMetric::Network,
        WidgetMetric::Gpu,
        WidgetMetric::Cpu,
        WidgetMetric::Network, // duplicate ignored
    ]);
    assert_eq!(
        custom_order.as_slice(),
        &[
            WidgetMetric::Network,
            WidgetMetric::Gpu,
            WidgetMetric::Cpu,
            WidgetMetric::Memory,
            WidgetMetric::Disk,
            WidgetMetric::Npu,
            WidgetMetric::Temperature,
            #[cfg(feature = "plus")]
            WidgetMetric::Power,
            #[cfg(feature = "plus")]
            WidgetMetric::Fan,
        ]
    );
    let custom = VeltSettings {
        widget_net_speed_order: NetSpeedOrder::DownloadTop,
        widget_metric_order: custom_order,
        widget_density: WidgetDensity::Compact,
        widget_show_labels: false,
        floating_pill_opacity: 95,
        ..VeltSettings::default()
    };
    let raw = serialize_settings(&custom);
    let parsed = parse_settings(&raw);
    assert_eq!(parsed.widget_net_speed_order, NetSpeedOrder::DownloadTop);
    assert_eq!(parsed.widget_metric_order, custom_order);
    assert_eq!(parsed.widget_density, WidgetDensity::Compact);
    assert!(!parsed.widget_show_labels);
    assert_eq!(parsed.floating_pill_opacity, 95);

    // Partial/unknown JSON metric array deduplicates and fills missing metrics.
    let partial = parse_settings(
        r#"{"widget_metric_order": ["temp", "cpu", "unknown_metric", "cpu"], "widget_density": "comfortable", "widget_net_speed_order": "download_top", "widget_show_labels": false}"#,
    );
    assert_eq!(partial.widget_density, WidgetDensity::Comfortable);
    assert_eq!(partial.widget_net_speed_order, NetSpeedOrder::DownloadTop);
    assert!(!partial.widget_show_labels);
    assert_eq!(
        partial.widget_metric_order.as_slice()[0],
        WidgetMetric::Temperature
    );
    assert_eq!(partial.widget_metric_order.as_slice()[1], WidgetMetric::Cpu);
    assert_eq!(
        partial.widget_metric_order.as_slice().len(),
        WIDGET_METRIC_COUNT
    );

    // Duplicates before unique tokens must not truncate later valid metrics (F8).
    let dedup_before_cap = parse_settings(
        r#"{"widget_metric_order": ["gpu", "gpu", "gpu", "gpu", "gpu", "gpu", "gpu", "network", "memory", "cpu"]}"#,
    );
    assert_eq!(
        &dedup_before_cap.widget_metric_order.as_slice()[..4],
        &[
            WidgetMetric::Gpu,
            WidgetMetric::Network,
            WidgetMetric::Memory,
            WidgetMetric::Cpu
        ]
    );

    // Empty or unsupported-only metric masks fall back to non-empty defaults on load (F7).
    let empty_masks = parse_settings(
        r#"{"floating_pill_enabled": true, "floating_pill_metrics": 0, "taskbar_display_enabled": true, "taskbar_display_metrics": 0}"#,
    );
    assert_eq!(
        empty_masks.floating_pill_metrics,
        MonitorMetrics::DEFAULT_FLOATING
    );
    assert_eq!(
        empty_masks.taskbar_display_metrics,
        MonitorMetrics::DEFAULT_TASKBAR
    );
    let unsupported_taskbar = parse_settings(
        r#"{"taskbar_display_enabled": true, "taskbar_display_metrics": 32}"#, // METRIC_NPU only
    );
    assert_eq!(
        unsupported_taskbar.taskbar_display_metrics,
        MonitorMetrics::DEFAULT_TASKBAR
    );
}

#[test]
fn widget_metric_move_and_non_empty_toggle_invariants() {
    let mut order = WidgetMetricOrder::default();
    assert!(!order.can_move_up_within(WidgetMetric::Cpu, FLOATING_SUPPORTED_METRICS));
    assert!(!order.move_up_within(WidgetMetric::Cpu, FLOATING_SUPPORTED_METRICS));
    assert!(order.can_move_down_within(WidgetMetric::Cpu, FLOATING_SUPPORTED_METRICS));
    assert!(order.move_down_within(WidgetMetric::Cpu, FLOATING_SUPPORTED_METRICS));
    assert_eq!(order.as_slice()[0], WidgetMetric::Memory);
    assert_eq!(order.as_slice()[1], WidgetMetric::Cpu);
    assert!(order.move_up_within(WidgetMetric::Cpu, FLOATING_SUPPORTED_METRICS));
    assert_eq!(order.as_slice()[0], WidgetMetric::Cpu);

    // Moving Npu up within FLOATING_SUPPORTED_METRICS skips unsupported Disk.
    assert!(order.move_up_within(WidgetMetric::Npu, FLOATING_SUPPORTED_METRICS));
    assert!(
        order.index_of(WidgetMetric::Npu).unwrap() < order.index_of(WidgetMetric::Gpu).unwrap()
    );
    #[cfg(feature = "plus")]
    assert!(!order.can_move_down_within(WidgetMetric::Fan, FLOATING_SUPPORTED_METRICS));
    #[cfg(not(feature = "plus"))]
    assert!(!order.can_move_down_within(WidgetMetric::Temperature, FLOATING_SUPPORTED_METRICS));

    // Non-empty toggle refuses to disable the last enabled metric.
    let mut metrics = MonitorMetrics::from_bits(METRIC_CPU | METRIC_MEM);
    assert!(metrics.toggle_non_empty(METRIC_MEM, FLOATING_SUPPORTED_METRICS));
    assert_eq!(metrics.bits(), METRIC_CPU);
    assert!(!metrics.toggle_non_empty(METRIC_CPU, FLOATING_SUPPORTED_METRICS));
    assert_eq!(metrics.bits(), METRIC_CPU);
    assert!(metrics.toggle_non_empty(METRIC_NET, FLOATING_SUPPORTED_METRICS));
    assert_eq!(metrics.bits(), METRIC_CPU | METRIC_NET);
}

#[test]
fn widget_metric_move_to_visible_slot_preserves_unsupported_metrics() {
    let taskbar_supported = [
        WidgetMetric::Cpu,
        WidgetMetric::Memory,
        WidgetMetric::Network,
        WidgetMetric::Gpu,
        WidgetMetric::Disk,
    ];
    let floating_supported = [
        WidgetMetric::Cpu,
        WidgetMetric::Memory,
        WidgetMetric::Network,
        WidgetMetric::Gpu,
        WidgetMetric::Npu,
        WidgetMetric::Temperature,
    ];

    // 5-item taskbar subset: default order is [Cpu, Memory, Network, Gpu, Disk, Npu, Temperature].
    let mut order = WidgetMetricOrder::default();
    // Same slot is a no-op.
    assert!(!order.move_to_visible_slot(WidgetMetric::Cpu, 0, &taskbar_supported));
    assert!(!order.move_to_visible_slot(WidgetMetric::Disk, 4, &taskbar_supported));
    // Unsupported metric is a no-op.
    assert!(!order.move_to_visible_slot(WidgetMetric::Npu, 0, &taskbar_supported));

    // Move Disk (slot 4) to first slot (0). Npu and Temperature stay at indices 5 and 6.
    assert!(order.move_to_visible_slot(WidgetMetric::Disk, 0, &taskbar_supported));
    assert_eq!(
        order.as_slice(),
        &[
            WidgetMetric::Disk,
            WidgetMetric::Cpu,
            WidgetMetric::Memory,
            WidgetMetric::Network,
            WidgetMetric::Gpu,
            WidgetMetric::Npu,
            WidgetMetric::Temperature,
            #[cfg(feature = "plus")]
            WidgetMetric::Power,
            #[cfg(feature = "plus")]
            WidgetMetric::Fan,
        ]
    );

    // Move Cpu (slot 1) to last slot (out-of-bounds clamped to 4).
    assert!(order.move_to_visible_slot(WidgetMetric::Cpu, 99, &taskbar_supported));
    assert_eq!(
        order.as_slice(),
        &[
            WidgetMetric::Disk,
            WidgetMetric::Memory,
            WidgetMetric::Network,
            WidgetMetric::Gpu,
            WidgetMetric::Cpu,
            WidgetMetric::Npu,
            WidgetMetric::Temperature,
            #[cfg(feature = "plus")]
            WidgetMetric::Power,
            #[cfg(feature = "plus")]
            WidgetMetric::Fan,
        ]
    );

    // 6-item floating subset: Disk is unsupported and sits at index 0.
    // Visible floating order is [Memory(0), Network(1), Gpu(2), Cpu(3), Npu(4), Temperature(5)].
    assert!(!order.move_to_visible_slot(WidgetMetric::Disk, 2, &floating_supported));
    assert!(!order.move_to_visible_slot(WidgetMetric::Gpu, 2, &floating_supported));

    // Move Temperature (slot 5) to slot 0; Disk must remain untouched at index 0.
    assert!(order.move_to_visible_slot(WidgetMetric::Temperature, 0, &floating_supported));
    assert_eq!(
        order.as_slice(),
        &[
            WidgetMetric::Disk,
            WidgetMetric::Temperature,
            WidgetMetric::Memory,
            WidgetMetric::Network,
            WidgetMetric::Gpu,
            WidgetMetric::Cpu,
            WidgetMetric::Npu,
            #[cfg(feature = "plus")]
            WidgetMetric::Power,
            #[cfg(feature = "plus")]
            WidgetMetric::Fan,
        ]
    );

    // Move Memory (slot 1) down to slot 4; Disk stays at index 0.
    assert!(order.move_to_visible_slot(WidgetMetric::Memory, 4, &floating_supported));
    assert_eq!(
        order.as_slice(),
        &[
            WidgetMetric::Disk,
            WidgetMetric::Temperature,
            WidgetMetric::Network,
            WidgetMetric::Gpu,
            WidgetMetric::Cpu,
            WidgetMetric::Memory,
            WidgetMetric::Npu,
            #[cfg(feature = "plus")]
            WidgetMetric::Power,
            #[cfg(feature = "plus")]
            WidgetMetric::Fan,
        ]
    );
}

#[test]
fn settings_parser_rejects_broken_json_invalid_bool_and_nested_duplicates() {
    let dir = std::env::temp_dir().join(format!("velt-settings-strict-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.json");
    std::fs::write(&path, "{broken}").unwrap();
    assert!(matches!(
        load_settings_checked_from(&path),
        SettingsLoadOutcome::LoadError(_)
    ));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{broken}");

    // Nested duplicate keys must not override or fabricate top-level fields.
    let nested = r#"{"nested": {"always_on_top": true}, "cpu_use_utility": false}"#;
    let parsed = parse_settings_json(nested).expect("valid json object");
    assert!(!parsed.always_on_top);
    assert!(!parsed.cpu_use_utility);

    // Invalid boolean literal should keep the field default instead of forcing false.
    let bad_bool = r#"{"hover_pause_sort": "not_a_bool"}"#;
    let parsed_bad = parse_settings_json(bad_bool).expect("valid json object");
    assert_eq!(
        parsed_bad.hover_pause_sort,
        VeltSettings::default().hover_pause_sort
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn validate_json_object_handles_utf16_surrogate_pairs() {
    assert!(validate_json_object(r#"{"note":"\uD83D\uDE00"}"#));
    assert!(validate_json_object(r#"{"note":"a\uD83D\uDE00b"}"#));
    assert!(!validate_json_object(r#"{"note":"\uD83D"}"#));
    assert!(!validate_json_object(r#"{"note":"\uDE00"}"#));
    assert!(!validate_json_object(r#"{"note":"\uD83D\u0041"}"#));
    assert!(!validate_json_object(r#"{"note":"\uD83Dx"}"#));
}
