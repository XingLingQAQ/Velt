//! Synthetic .bin images, a fake ownership callback and disposable files only.
use super::{
    file_ops,
    maintenance::{PublicationError, begin_removal, install_pair, remove_pair},
    retry::{self, Intent},
};
use std::{cell::Cell, fs, path::PathBuf};

struct Fixture {
    dir: PathBuf,
    app: PathBuf,
    helper: PathBuf,
}
const NEXT: [&[u8]; 2] = [b"next program", b"next helper"];
const OLD: [&[u8]; 2] = [b"old program", b"old helper"];
impl Fixture {
    fn new(upgrade: bool) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "velt-pair-test-{}",
            file_ops::random_name().unwrap()
        ));
        fs::create_dir(&dir).unwrap();
        let app = dir.join("program.bin");
        let helper = dir.join("helper.bin");
        if upgrade {
            fs::write(&app, OLD[0]).unwrap();
            fs::write(&helper, OLD[1]).unwrap();
        }
        fs::write(dir.join("keep.bin"), b"user").unwrap();
        Self { dir, app, helper }
    }
    fn begin(&self, upgrade: bool) -> Intent {
        Intent::begin(
            [&self.app, &self.helper],
            if upgrade { OLD.map(Some) } else { [None, None] },
            Some(NEXT),
            upgrade,
        )
        .unwrap()
    }
    fn resume(&self, registered: bool) -> Result<(), String> {
        install_pair(
            &self.app,
            &self.helper,
            NEXT[0],
            NEXT[1],
            registered,
            || Ok(()),
        )
    }
    fn ensure_next(&self) {
        assert_eq!(fs::read(&self.app).unwrap(), NEXT[0]);
        assert_eq!(fs::read(&self.helper).unwrap(), NEXT[1]);
        assert!(!retry::pending(&self.dir).unwrap());
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        assert_eq!(fs::read(self.dir.join("keep.bin")).unwrap(), b"user");
        for file in [
            &self.app,
            &self.helper,
            &self.dir.join("keep.bin"),
            &self.dir.join(retry::NAME),
        ] {
            if file.is_file() {
                fs::remove_file(file).unwrap();
            }
        }
        fs::remove_dir(&self.dir).unwrap();
    }
}

#[test]
fn retry_before_and_after_every_install_checkpoint() {
    for upgrade in [false, true] {
        for cut in 0..=6 {
            let f = Fixture::new(upgrade);
            let mut journal = f.begin(upgrade);
            if cut >= 1 {
                file_ops::atomic_write(&f.helper, NEXT[1]).unwrap();
            }
            if cut >= 2 {
                journal.mark(1).unwrap();
            }
            if cut >= 3 {
                file_ops::atomic_write(&f.app, NEXT[0]).unwrap();
            }
            if cut >= 4 {
                journal.mark(2).unwrap();
            }
            // cut 5 models a matching registration before the final progress byte.
            if cut >= 6 {
                journal.mark(3).unwrap();
            }
            drop(journal); // no retirement/rollback: simulate process interruption
            f.resume(upgrade || cut >= 5).unwrap();
            f.ensure_next();
            f.resume(true).unwrap();
            f.ensure_next();
        }
    }
}

#[test]
fn retry_partial_publication_keeps_both_images_and_the_original_intent() {
    for upgrade in [false, true] {
        let f = Fixture::new(upgrade);
        let error = install_pair(&f.app, &f.helper, NEXT[0], NEXT[1], upgrade, || {
            Err(PublicationError::Uncertain("injected".into()))
        })
        .unwrap_err();
        assert!(error.contains(crate::i18n::strings().maint_reg_uncertain_prefix));
        assert!(retry::pending(&f.dir).unwrap());
        assert_eq!(fs::read(&f.app).unwrap(), NEXT[0]);
        assert_eq!(fs::read(&f.helper).unwrap(), NEXT[1]);
        // A separately verified registration is required on the next attempt.
        for _ in 0..2 {
            f.resume(true).unwrap();
            f.ensure_next();
        }
    }
}

#[test]
fn retry_requires_same_location_files_package_and_exclusive_handle() {
    let f = Fixture::new(false);
    let other = Fixture::new(false);
    let live = f.begin(false);
    assert!(f.resume(false).is_err());
    drop(live);
    let marker = f.dir.join(retry::NAME);
    let bytes = fs::read(&marker).unwrap();
    fs::write(other.dir.join(retry::NAME), &bytes).unwrap();
    assert!(other.resume(false).is_err());
    assert!(!other.app.exists() && !other.helper.exists());
    assert!(
        install_pair(
            &f.app,
            &f.helper,
            b"another package",
            NEXT[1],
            false,
            || Ok(())
        )
        .is_err()
    );
    assert!(begin_removal(&f.app, &f.helper).is_err());
    assert_eq!(fs::read(&marker).unwrap(), bytes);
    fs::write(&f.app, b"unknown").unwrap();
    assert!(f.resume(false).is_err());
    assert_eq!(fs::read(&f.app).unwrap(), b"unknown");
    assert!(!f.helper.exists());
}

#[test]
fn invalid_or_preexisting_intent_is_never_replaced() {
    let f = Fixture::new(true);
    drop(f.begin(true));
    let file = f.dir.join(retry::NAME);
    let valid = fs::read(&file).unwrap();
    let mut modified = valid.clone();
    modified[40] ^= 1;
    let mut malformed = valid.clone();
    malformed.extend([1, 3]);
    for data in [
        b"unrelated bytes".to_vec(),
        valid[..valid.len() - 1].to_vec(),
        modified,
        malformed,
    ] {
        fs::write(&file, &data).unwrap();
        assert!(f.resume(true).is_err());
        assert_eq!(fs::read(&file).unwrap(), data);
        assert_eq!(fs::read(&f.app).unwrap(), OLD[0]);
        assert_eq!(fs::read(&f.helper).unwrap(), OLD[1]);
    }
}

#[test]
fn retry_rollback_never_overwrites_an_intervening_file_change() {
    let f = Fixture::new(true);
    let out = install_pair(&f.app, &f.helper, NEXT[0], NEXT[1], true, || {
        fs::write(&f.app, b"changed").unwrap();
        Err(PublicationError::NotStarted("cancel".into()))
    });
    assert!(out.is_err());
    assert_eq!(fs::read(&f.app).unwrap(), b"changed");
    assert_eq!(fs::read(&f.helper).unwrap(), OLD[1]);
    assert!(f.resume(true).is_err());
    assert!(retry::pending(&f.dir).unwrap());
}

#[test]
fn retry_removal_preserves_registration_until_critical_cleanup() {
    for cut in 0..=4 {
        let f = Fixture::new(true);
        let owner = Cell::new(true);
        let mut step = 0;
        let result = remove_pair(
            begin_removal(&f.app, &f.helper).unwrap(),
            &f.app,
            &f.helper,
            || {
                let i = step;
                step += 1;
                if cut == i {
                    Err("owner check".into())
                } else {
                    Ok(())
                }
            },
            || {
                if cut == 3 {
                    return Err("helper busy".into());
                }
                fs::remove_file(&f.helper).map_err(|e| e.to_string())
            },
            || {
                if cut == 4 {
                    return Err("unregister".into());
                }
                owner.set(false);
                Ok(())
            },
        );
        assert!(result.is_err() && owner.get());
        assert!(retry::pending(&f.dir).unwrap());
        if cut == 0 {
            assert!(f.app.exists() && f.helper.exists());
        }
        if cut == 3 {
            assert!(f.helper.exists());
        }
        // A second interrupted attempt does not discard the saved intent.
        let retry = begin_removal(&f.app, &f.helper).unwrap();
        drop(retry);
        remove_pair(
            begin_removal(&f.app, &f.helper).unwrap(),
            &f.app,
            &f.helper,
            || Ok(()),
            || fs::remove_file(&f.helper).map_err(|e| e.to_string()),
            || {
                owner.set(false);
                Ok(())
            },
        )
        .unwrap();
        assert!(!f.app.exists() && !f.helper.exists() && !owner.get());
        assert!(!retry::pending(&f.dir).unwrap());
    }
}

#[test]
fn retry_removal_refuses_changed_helper_and_post_removal_allows_a_clean_install() {
    let f = Fixture::new(true);
    let intent = begin_removal(&f.app, &f.helper).unwrap();
    fs::write(&f.helper, b"unrecognized").unwrap();
    assert!(
        remove_pair(
            intent,
            &f.app,
            &f.helper,
            || Ok(()),
            || panic!("unexpected cleanup"),
            || panic!("unexpected unregistration")
        )
        .is_err()
    );
    assert_eq!(fs::read(&f.app).unwrap(), OLD[0]);
    assert_eq!(fs::read(&f.helper).unwrap(), b"unrecognized");
    assert!(begin_removal(&f.app, &f.helper).is_err());
    fs::write(&f.helper, OLD[1]).unwrap();
    let mut old = begin_removal(&f.app, &f.helper).unwrap();
    fs::remove_file(&f.app).unwrap();
    old.mark(1).unwrap();
    fs::remove_file(&f.helper).unwrap();
    old.mark(2).unwrap();
    drop(old);
    assert!(f.resume(false).is_err());
    assert!(!retry::pending(&f.dir).unwrap());
    f.resume(false).unwrap();
    f.ensure_next();
}
