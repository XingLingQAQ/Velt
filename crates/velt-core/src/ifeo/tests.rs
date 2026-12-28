//! Regression tests for Image File Execution Options compatibility handling.
use super::*;

#[test]
fn debugger_matching_trims_whitespace_outer_quotes_and_ifeo_arg() {
    assert!(debugger_matches(
        "  \"C:\\Velt\\velt.exe\"  ",
        "c:\\velt\\velt.exe"
    ));
    assert!(debugger_matches(
        "\"C:\\Velt\\velt.exe\" --ifeo-taskmgr",
        "c:\\velt\\velt.exe"
    ));
    assert!(debugger_matches(
        "C:\\Velt\\velt.exe --IFEO-TASKMGR",
        "C:\\VELT\\VELT.EXE"
    ));
    assert!(debugger_matches(
        "\"C:\\Program Files\\Velt\\velt.exe\" --from-taskmgr",
        r"c:\program files\velt\velt.exe"
    ));
    assert!(debugger_matches(
        r"C:\Program Files\Velt\velt.exe --FROM-TASKMGR",
        r"\\?\C:\Program Files\Velt\velt.exe"
    ));
    assert!(debugger_matches(
        r#""\\?\C:\Program Files\Velt\velt.exe" --ifeo-taskmgr"#,
        r"C:\Program Files\Velt\velt.exe"
    ));
    assert!(debugger_matches(
        r#""C:/Program Files/Velt/velt.exe" --ifeo-taskmgr"#,
        r"C:\Program Files\Velt\velt.exe"
    ));
    assert!(debugger_matches("C:\\Velt\\velt.exe", "C:\\VELT\\VELT.EXE"));
    assert!(!debugger_matches(
        "C:\\Velt\\other.exe",
        "C:\\Velt\\velt.exe"
    ));
}

#[test]
fn format_ifeo_debugger_strips_extended_prefix_and_quotes_spaces() {
    assert_eq!(
        format_ifeo_debugger(r"\\?\C:\Program Files\Velt\velt.exe"),
        r#""C:\Program Files\Velt\velt.exe" --ifeo-taskmgr"#
    );
    assert_eq!(
        format_ifeo_debugger(r"C:/Tools/My Velt/velt.exe"),
        r#""C:\Tools\My Velt\velt.exe" --ifeo-taskmgr"#
    );
    assert_eq!(
        format_ifeo_debugger(r"\\?\UNC\files\share\velt.exe"),
        r#""\\files\share\velt.exe" --ifeo-taskmgr"#
    );
    assert!(needs_ifeo_sync(
        r#""C:\Program Files\Velt\velt.exe" --from-taskmgr"#,
        r"C:\Program Files\Velt\velt.exe"
    ));
    assert!(needs_ifeo_sync(
        r#""\\?\C:\Program Files\Velt\velt.exe" --ifeo-taskmgr"#,
        r"C:\Program Files\Velt\velt.exe"
    ));
}

#[test]
fn format_ifeo_debugger_preserves_verbatim_prefix_when_stripping_would_alter_target() {
    let trailing_dot = r"\\?\C:\Tools.\velt.exe";
    assert_eq!(
        format_ifeo_debugger(trailing_dot),
        r#""\\?\C:\Tools.\velt.exe" --ifeo-taskmgr"#
    );
    assert!(debugger_matches(
        r#""\\?\C:\Tools.\velt.exe" --ifeo-taskmgr"#,
        trailing_dot
    ));
    assert!(!debugger_matches(
        r#""C:\Tools\velt.exe" --ifeo-taskmgr"#,
        trailing_dot
    ));
    assert!(!needs_ifeo_sync(
        r#""\\?\C:\Tools.\velt.exe" --ifeo-taskmgr"#,
        trailing_dot
    ));

    let trailing_space = r"\\?\C:\Tools \velt.exe";
    assert_eq!(
        format_ifeo_debugger(trailing_space),
        r#""\\?\C:\Tools \velt.exe" --ifeo-taskmgr"#
    );

    let trailing_dot_unc = r"\\?\UNC\files\share.\velt.exe";
    assert_eq!(
        format_ifeo_debugger(trailing_dot_unc),
        r#""\\?\UNC\files\share.\velt.exe" --ifeo-taskmgr"#
    );
}

#[test]
fn needs_ifeo_sync_upgrades_legacy_and_portable_sibling_versions() {
    let cur = r"C:\Program Files\Velt\velt.exe";
    assert!(!needs_ifeo_sync(
        r#""C:\Program Files\Velt\velt.exe" --ifeo-taskmgr"#,
        cur
    ));
    assert!(needs_ifeo_sync(r#""C:\Program Files\Velt\velt.exe""#, cur));
    assert!(needs_ifeo_sync(r"C:\Program Files\Velt\velt.exe", cur));
    assert!(!needs_ifeo_sync(r#""D:\Old\velt.exe""#, cur));
    assert!(!needs_ifeo_sync(
        r#""C:\Program Files\Pulse\pulse.exe""#,
        cur
    ));
    assert!(needs_ifeo_sync(
        r#""c:\program files\velt\velt.exe" --ifeo-taskmgr"#,
        cur
    ));
    assert!(!needs_ifeo_sync(r#""C:\Sysinternals\procexp64.exe""#, cur));

    let portable_new = r"D:\Tools\velt-v0.2.8-x64.exe";
    assert!(needs_ifeo_sync(
        r#""D:\Tools\velt-v0.2.7-x64.exe" --ifeo-taskmgr"#,
        portable_new
    ));
    assert!(needs_ifeo_sync(
        r#""D:\Tools\velt-v0.2.7-x64.exe""#,
        portable_new
    ));
    assert!(!needs_ifeo_sync(
        r#""D:\Tools\velt-v0.2.8-x64.exe" --ifeo-taskmgr"#,
        portable_new
    ));
    assert!(!needs_ifeo_sync(
        r#""E:\Other\velt-v0.2.7-x64.exe" --ifeo-taskmgr"#,
        portable_new
    ));
}

#[test]
fn remove_classification_distinguishes_removed_missing_and_foreign() {
    let cur = r"D:\Tools\velt-v0.2.8-x64.exe";
    assert_eq!(
        classify_remove_existing(None, cur),
        IfeoRemoveOutcome::Missing
    );
    assert_eq!(
        classify_remove_existing(
            Some((REG_SZ.0, r#""D:\Tools\velt-v0.2.8-x64.exe" --ifeo-taskmgr"#)),
            cur
        ),
        IfeoRemoveOutcome::Removed
    );
    assert_eq!(
        classify_remove_existing(Some((REG_SZ.0, r#""D:\Tools\velt-v0.2.7-x64.exe""#)), cur),
        IfeoRemoveOutcome::Removed
    );
    assert_eq!(
        classify_remove_existing(Some((REG_SZ.0, r#""C:\Sysinternals\procexp64.exe""#)), cur),
        IfeoRemoveOutcome::Foreign
    );
    assert_eq!(
        classify_remove_existing(Some((REG_SZ.0, r#""C:\Other\velt.exe""#)), cur),
        IfeoRemoveOutcome::Foreign
    );
}

#[test]
fn ownership_rejects_relative_paths_arguments_and_other_installations() {
    let current = r"C:\Velt\velt.exe";
    for debugger in [
        r"D:\Velt\velt.exe",
        "velt.exe",
        r#""C:\Velt\velt.exe" --debug"#,
        r"C:\Velt\pulse.exe",
        "",
    ] {
        assert!(!debugger_matches(debugger, current));
    }
    assert!(!debugger_matches("velt.exe", "velt.exe"));
}

#[test]
fn portable_filename_and_ifeo_classification_handle_utf8_boundaries() {
    assert!(!is_velt_portable_filename("abcde中文.exe"));
    assert!(!is_velt_portable_filename("velt-v中文"));
    assert!(is_velt_portable_filename("velt.exe"));
    assert!(is_velt_portable_filename("VELT-v0.3.2-X64.EXE"));
    assert!(is_velt_portable_filename("velt-v中文.exe"));

    let current_exe = r"C:\Apps\velt.exe";
    for debugger in [
        r#""C:\Apps\abcde中文.exe" --ifeo-taskmgr"#,
        r#""C:\Apps\velt-v中文" --ifeo-taskmgr"#,
    ] {
        assert!(!needs_ifeo_sync(debugger, current_exe));
        assert_eq!(
            classify_remove_existing(Some((REG_SZ.0, debugger)), current_exe),
            IfeoRemoveOutcome::Foreign
        );
    }
}

#[test]
fn elevation_and_ifeo_queries_are_read_only() {
    let _ = is_elevated();
    let _ = is_taskmgr_replaced();
}
