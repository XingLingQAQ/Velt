//! Pure maintenance decisions plus narrowly scoped, reversible file operations.
use super::file_ops;
use crate::config::{is_velt_ifeo_debugger, normalize_install_dir, validate_install_dir};
use std::{fs, path::Path};

pub(super) fn authorize_location(
    selected: &str,
    registered: Option<&str>,
    uninstall: bool,
    target_exists: bool,
) -> Result<(), String> {
    let s = crate::i18n::strings();
    validate_install_dir(selected)?;
    if let Some(owner) = registered {
        validate_install_dir(owner)?;
        if !normalize_install_dir(owner).eq_ignore_ascii_case(&normalize_install_dir(selected)) {
            return Err(format!(
                "{}{owner}{}",
                s.maint_other_install_prefix, s.maint_other_install_suffix
            ));
        }
    } else if uninstall || target_exists {
        return Err(s.maint_unverified_dir.into());
    }
    Ok(())
}

pub(super) fn check_quiet(active: bool) -> Result<(), String> {
    if active {
        Err(crate::i18n::strings().maint_velt_running.into())
    } else {
        Ok(())
    }
}

pub(super) fn clear_owned_binding(
    install_dir: &str,
    mut read: impl FnMut() -> Result<Option<String>, String>,
    clear: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if read()?.is_some_and(|value| is_velt_ifeo_debugger(&value, install_dir)) {
        clear()?;
        if read()?.is_some_and(|value| is_velt_ifeo_debugger(&value, install_dir)) {
            return Err(crate::i18n::strings().maint_old_binding_remains.into());
        }
    }
    Ok(())
}

// Only documented, per-user Velt files. Never recurse, touch legacy Pulse,
// or infer ownership of other files from the name of their parent directory.
const USER_FILES: [&str; 5] = [
    "settings.json",
    "history.bin",
    "rules.json",
    "clean_history.json",
    "process_watch.bin",
];

pub(super) fn clean_data(root: &Path) -> Result<(), String> {
    let s = crate::i18n::strings();
    let dir = root.join("Velt");
    if !dir.try_exists().map_err(|e| e.to_string())? {
        return Ok(());
    }
    file_ops::reject_reparse_path(&dir).map_err(|e| e.to_string())?;
    if !dir.is_dir() {
        return Err(s.maint_config_not_dir.into());
    }
    let mut owned = Vec::new();
    for name in USER_FILES {
        let path = dir.join(name);
        if path.try_exists().map_err(|e| e.to_string())? {
            file_ops::reject_reparse_path(&path).map_err(|e| e.to_string())?;
            if !path.is_file() {
                return Err(format!("{name}{}", s.maint_not_regular_file_suffix));
            }
            owned.push(path);
        }
    }
    for path in owned {
        fs::remove_file(&path).map_err(|e| {
            format!(
                "{}{}{}{e}",
                s.maint_clean_incomplete_prefix,
                path.display(),
                s.maint_clean_incomplete_mid
            )
        })?;
    }
    Ok(())
}

fn previous(path: &Path) -> Result<Option<Vec<u8>>, String> {
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Ok(None);
    }
    file_ops::reject_reparse_path(path).map_err(|e| e.to_string())?;
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > 128 * 1024 * 1024 {
        return Err(format!(
            "{}{}",
            crate::i18n::strings().maint_backup_failed_prefix,
            path.display()
        ));
    }
    fs::read(path).map(Some).map_err(|e| e.to_string())
}

fn restore(path: &Path, bytes: Option<&[u8]>) -> std::io::Result<()> {
    match bytes {
        Some(content) => file_ops::atomic_write(path, content),
        None => fs::remove_file(path),
    }
}

fn unchanged(path: &Path, expected: Option<&[u8]>) -> Result<(), String> {
    if previous(path)?.as_deref() != expected {
        return Err(format!(
            "{}{}",
            crate::i18n::strings().maint_file_changed_prefix,
            path.display()
        ));
    }
    Ok(())
}

pub(super) enum PublicationError {
    NotStarted(String),
    Uncertain(String),
}

pub(super) fn install_pair(
    app: &Path,
    helper: &Path,
    app_bytes: &[u8],
    helper_bytes: &[u8],
    registered: bool,
    register: impl FnOnce() -> Result<(), PublicationError>,
) -> Result<(), String> {
    let old_app = previous(app)?;
    let old_helper = previous(helper)?;
    let before = [old_app.as_deref(), old_helper.as_deref()];
    let paths = [app, helper];
    let payload = [app_bytes, helper_bytes];
    let mut intent = super::retry::Intent::begin(paths, before, Some(payload), registered)?;
    let mut changed = [false; 2];
    let mut uncertain = false;
    let s = crate::i18n::strings();
    let result = (|| {
        for (step, idx) in [(1, 1), (2, 0)] {
            unchanged(paths[idx], before[idx])?;
            if before[idx] != Some(payload[idx]) {
                file_ops::atomic_write(paths[idx], payload[idx]).map_err(|e| {
                    format!(
                        "{}{}{}{e}",
                        s.maint_save_failed_prefix,
                        paths[idx].display(),
                        s.maint_save_failed_sep
                    )
                })?;
                changed[idx] = true;
            }
            unchanged(paths[idx], Some(payload[idx]))?;
            intent.mark(step)?;
        }
        unchanged(helper, Some(helper_bytes))?;
        register().map_err(|e| match e {
            PublicationError::NotStarted(error) => error,
            PublicationError::Uncertain(error) => {
                uncertain = true;
                error
            }
        })
    })();
    if let Err(error) = result {
        if uncertain {
            return Err(format!("{}{error}", s.maint_reg_uncertain_prefix));
        }
        let mut errors = vec![error];
        for idx in 0..2 {
            if changed[idx] {
                let outcome = unchanged(paths[idx], Some(payload[idx])).and_then(|()| {
                    restore(paths[idx], before[idx]).map_err(|e| {
                        format!("{}{}{e}", paths[idx].display(), s.maint_rollback_failed_mid)
                    })
                });
                if let Err(reason) = outcome {
                    errors.push(reason);
                }
            }
        }
        // Never retire the original intent after rolling back only the latest
        // attempt of a partially published pair. A retry must know its scope.
        let restored = (0..2).all(|idx| {
            previous(paths[idx]).ok().is_some_and(|bytes| {
                intent
                    .matches_original(idx, bytes.as_deref())
                    .unwrap_or(false)
            })
        });
        if restored {
            if let Err(reason) = intent.finish() {
                errors.push(reason);
            }
        } else {
            errors.push(s.maint_unfinished_record.into());
        }
        return Err(errors.join(s.maint_error_joiner));
    }
    // Registration succeeded: never roll files back on a retirement error.
    intent.mark(3)?;
    intent.finish()
}

pub(super) fn begin_removal(app: &Path, helper: &Path) -> Result<super::retry::Intent, String> {
    let old_app = previous(app)?;
    let old_helper = previous(helper)?;
    super::retry::Intent::begin(
        [app, helper],
        [old_app.as_deref(), old_helper.as_deref()],
        None,
        true,
    )
}

/// The caller revalidates the registered owner and product bindings; this
/// routine only accepts the original images or already completed removals.
pub(super) fn remove_pair(
    mut intent: super::retry::Intent,
    app: &Path,
    helper: &Path,
    mut verify: impl FnMut() -> Result<(), String>,
    clean_helper: impl FnOnce() -> Result<(), String>,
    unregister: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let s = crate::i18n::strings();
    verify()?;
    let owned = |intent: &super::retry::Intent, index, path: &Path| -> Result<bool, String> {
        let bytes = previous(path)?;
        if bytes.is_some() && !intent.matches_original(index, bytes.as_deref())? {
            return Err(format!(
                "{}{}",
                s.maint_target_changed_prefix,
                path.display()
            ));
        }
        Ok(bytes.is_some())
    };
    let have_helper = owned(&intent, 1, helper)?;
    if owned(&intent, 0, app)? {
        if !have_helper {
            return Err(s.maint_uninstaller_changed.into());
        }
        fs::remove_file(app).map_err(|e| format!("{}{e}", s.maint_app_still_present_prefix))?;
    }
    intent.mark(1)?;
    verify()?;
    unchanged(app, None)?;
    if owned(&intent, 1, helper)? {
        clean_helper()?;
    }
    // The helper may be the running uninstaller, scheduled for cleanup on
    // restart. If it remains, it must still be the exact original file.
    owned(&intent, 1, helper)?;
    intent.mark(2)?;
    verify()?;
    unchanged(app, None)?;
    unregister()?;
    intent.mark(3)?;
    intent.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    const DIR: &str = r"C:\Apps\Velt";

    #[test]
    fn location_and_running_guards_precede_changes() {
        assert!(authorize_location(DIR, None, false, false).is_ok());
        assert!(authorize_location(DIR, None, true, true).is_err());
        assert!(authorize_location(DIR, None, false, true).is_err());
        assert!(authorize_location(DIR, Some(r"D:\Other"), true, true).is_err());
        assert!(authorize_location(DIR, Some(r"c:\apps\velt\"), true, true).is_ok());
        assert!(check_quiet(true).is_err());
        assert!(check_quiet(false).is_ok());
    }

    #[test]
    fn unreadable_or_uncleared_bindings_stop_removal() {
        let mine = || Ok(Some(r#""C:\Apps\Velt\velt.exe" --ifeo-taskmgr"#.into()));
        assert!(clear_owned_binding(DIR, || Err("busy".into()), || panic!()).is_err());
        assert!(clear_owned_binding(DIR, || Ok(None), || panic!()).is_ok());
        assert!(clear_owned_binding(DIR, || Ok(Some("foreign".into())), || panic!()).is_ok());
        assert!(clear_owned_binding(DIR, mine, || Err("denied".into())).is_err());
        assert!(clear_owned_binding(DIR, mine, || Ok(())).is_err());
        let mut reads = [mine(), Ok(None)].into_iter();
        assert!(clear_owned_binding(DIR, || reads.next().unwrap(), || Ok(())).is_ok());
    }

    #[test]
    fn data_scope_is_non_recursive_and_leaves_legacy_untouched() {
        let root = std::env::temp_dir().join(file_ops::random_name().unwrap());
        fs::create_dir(&root).unwrap();
        clean_data(&root).unwrap();
        let dir = root.join("Velt");
        fs::create_dir(&dir).unwrap();
        fs::create_dir(root.join("Pulse")).unwrap();
        fs::write(root.join("Pulse/settings.json"), b"legacy").unwrap();
        fs::write(dir.join("notes.txt"), b"other").unwrap();
        fs::write(dir.join("settings.json"), b"known").unwrap();
        fs::create_dir(dir.join("history.bin")).unwrap();
        assert!(clean_data(&root).is_err());
        assert!(dir.join("settings.json").exists());
        fs::remove_dir(dir.join("history.bin")).unwrap();
        clean_data(&root).unwrap();
        clean_data(&root).unwrap();
        assert!(!dir.join("settings.json").exists());
        assert_eq!(fs::read(dir.join("notes.txt")).unwrap(), b"other");
        assert_eq!(
            fs::read(root.join("Pulse/settings.json")).unwrap(),
            b"legacy"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_pair_publication_restores_both_files_and_supports_retry() {
        let root = std::env::temp_dir().join(file_ops::random_name().unwrap());
        fs::create_dir(&root).unwrap();
        let app = root.join("a.bin");
        let helper = root.join("b.bin");
        let failed = || Err(PublicationError::NotStarted("injected".into()));
        assert!(install_pair(&app, &helper, b"a", b"b", false, failed).is_err());
        assert!(!app.exists() && !helper.exists());
        fs::write(&app, b"old-a").unwrap();
        fs::write(&helper, b"old-b").unwrap();
        assert!(install_pair(&app, &helper, b"a", b"b", true, failed).is_err());
        assert_eq!(fs::read(&app).unwrap(), b"old-a");
        assert_eq!(fs::read(&helper).unwrap(), b"old-b");
        for _ in 0..2 {
            install_pair(&app, &helper, b"a", b"b", true, || Ok(())).unwrap();
            assert_eq!(fs::read(&app).unwrap(), b"a");
            assert_eq!(fs::read(&helper).unwrap(), b"b");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
