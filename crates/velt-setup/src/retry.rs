//! Durable, location-bound retry intent for the two product-owned images.
//! No command lines, payload bytes or paths are read from this file. It is
//! evidence of progress, *not* authority to install or remove a file.
use super::file_ops;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::Path,
};
use windows::Win32::{
    Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE},
    Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash},
    Storage::FileSystem::{
        DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO, FILE_FLAG_OPEN_REPARSE_POINT,
        FileDispositionInfo, SetFileInformationByHandle,
    },
};

pub(super) const NAME: &str = ".velt-maintenance-v1";
const MAGIC: &[u8] = b"Velt-maintenance\x01";
const FRESH: u8 = 1;
const REPLACE: u8 = 2;
const REMOVE: u8 = 3;
type Digest = [u8; 32];

fn incompatible_err() -> &'static str {
    crate::i18n::strings().retry_incompatible
}

fn invalid_err() -> &'static str {
    crate::i18n::strings().retry_invalid
}

fn digest(bytes: &[u8]) -> Result<Digest, String> {
    let s = crate::i18n::strings();
    if bytes.len() > 128 * 1024 * 1024 {
        return Err(s.retry_file_too_large.into());
    }
    let mut out = [0; 32];
    // SAFETY: SHA-256 pseudo-handle is managed by Windows. The bounded input
    // and fixed-size output are valid for the duration of this call.
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut out) }
        .ok()
        .map_err(|e| format!("{}{e}", s.retry_digest_failed_prefix))?;
    Ok(out)
}

fn check_io(e: std::io::Error) -> String {
    format!("{}{e}", crate::i18n::strings().retry_io_failed_prefix)
}

pub(super) fn pending(parent: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(parent.join(NAME)) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(check_io(e)),
    }
}

pub(super) struct Intent {
    file: File,
    _directory: file_ops::StagingDir,
    old: [Option<Digest>; 2],
    stage: u8,
}

impl Intent {
    pub(super) fn begin(
        paths: [&Path; 2],
        before: [Option<&[u8]>; 2],
        payload: Option<[&[u8]; 2]>,
        registered: bool,
    ) -> Result<Self, String> {
        let parent = paths[0].parent().ok_or_else(invalid_err)?;
        if paths[1].parent() != Some(parent) || paths[0] == paths[1] {
            return Err(invalid_err().into());
        }
        let directory = file_ops::StagingDir::open(parent).map_err(check_io)?;
        let mut binding = Vec::new();
        for path in paths {
            for ch in path.as_os_str().encode_wide().chain(Some(0)) {
                binding.extend_from_slice(&ch.to_le_bytes());
            }
        }
        let identity = digest(&binding)?;
        let current = [
            before[0].map(digest).transpose()?,
            before[1].map(digest).transpose()?,
        ];
        let desired = match payload {
            Some(pair) => [Some(digest(pair[0])?), Some(digest(pair[1])?)],
            None => [None, None],
        };
        let purpose = match (payload.is_some(), registered) {
            (true, true) => REPLACE,
            (true, false) => FRESH,
            (false, true) => REMOVE,
            (false, false) => return Err(incompatible_err().into()),
        };
        let marker = parent.join(NAME);
        // Publish a complete immutable header without replacing any existing
        // file. Only a validated, exclusively-open handle can append progress.
        if !pending(parent)? {
            if (purpose == FRESH && current != [None, None])
                || (purpose == REMOVE && current[1].is_none())
            {
                return Err(incompatible_err().into());
            }
            let mut data = MAGIC.to_vec();
            data.push(purpose);
            data.extend_from_slice(&identity);
            for item in current.into_iter().chain(desired) {
                data.push(u8::from(item.is_some()));
                data.extend_from_slice(&item.unwrap_or_default());
            }
            let seal = digest(&data)?;
            data.extend_from_slice(&seal);
            let staging = file_ops::StagingDir::create(parent).map_err(check_io)?;
            let temp = staging.path.join("intent");
            let published = file_ops::write_new(&temp, &data)
                .and_then(|_| file_ops::move_file(&temp, &marker, false));
            let path = staging.path.clone();
            if published.is_err() {
                let _ = fs::remove_file(&temp);
            }
            drop(staging);
            let _ = fs::remove_dir(path);
            published.map_err(check_io)?;
        }
        file_ops::reject_reparse_path(&marker).map_err(check_io)?;
        let mut file = OpenOptions::new()
            .access_mode(GENERIC_READ.0 | GENERIC_WRITE.0 | DELETE.0)
            .read(true)
            .write(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
            .open(&marker)
            .map_err(check_io)?;
        let meta = file.metadata().map_err(check_io)?;
        if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return Err(invalid_err().into());
        }
        let body = MAGIC.len() + 1 + 32 + 4 * 33;
        let header = body + 32;
        if !(header..=header + 3).contains(&(meta.len() as usize)) || meta.len() > 512 {
            return Err(invalid_err().into());
        }
        let mut data = vec![0; meta.len() as usize];
        file.read_exact(&mut data).map_err(check_io)?;
        if !data.starts_with(MAGIC)
            || data[body..header] != digest(&data[..body])?
            || data[header..] != [1, 2, 3][..data.len() - header]
        {
            return Err(invalid_err().into());
        }
        let saved = data[MAGIC.len()];
        if data[MAGIC.len() + 1..MAGIC.len() + 33] != identity {
            return Err(incompatible_err().into());
        }
        let mut fields = [None; 4];
        for (slot, chunk) in fields
            .iter_mut()
            .zip(data[MAGIC.len() + 33..body].as_chunks::<33>().0)
        {
            match chunk[0] {
                0 if chunk[1..].iter().all(|&b| b == 0) => {}
                1 => *slot = Some(chunk[1..].try_into().map_err(|_| invalid_err())?),
                _ => return Err(invalid_err().into()),
            }
        }
        let old = [fields[0], fields[1]];
        let stage = (data.len() - header) as u8;
        if saved == REMOVE
            && purpose == FRESH
            && stage >= 2
            && current == [None, None]
            && fields[2..] == [None, None]
        {
            // Only a confirmed new install into an empty, unregistered slot
            // may close a completed removal interrupted at final retirement.
            Self {
                file,
                _directory: directory,
                old,
                stage,
            }
            .finish()?;
            return Err(crate::i18n::strings().retry_prev_removal_verified.into());
        }
        if (saved != purpose && !(saved == FRESH && purpose == REPLACE && current == desired))
            || fields[2..] != desired
            || (saved == FRESH && old != [None, None])
            || (saved == REMOVE
                && (old[1].is_none()
                    || (current[1].is_none() && (current[0].is_some() || stage < 1))))
        {
            return Err(incompatible_err().into());
        }
        for index in 0..2 {
            if current[index] != old[index] && current[index] != desired[index] {
                return Err(incompatible_err().into());
            }
        }
        // Never trust a digest in an unregistered directory as proof that an
        // existing file can be replaced. Require the actual selected bytes.
        if purpose == FRESH
            && before
                .into_iter()
                .zip(payload.ok_or_else(incompatible_err)?)
                .any(|(live, new)| live.is_some_and(|b| b != new))
        {
            return Err(incompatible_err().into());
        }
        Ok(Self {
            file,
            _directory: directory,
            old,
            stage,
        })
    }

    pub(super) fn matches_original(
        &self,
        index: usize,
        bytes: Option<&[u8]>,
    ) -> Result<bool, String> {
        Ok(self.old[index] == bytes.map(digest).transpose()?)
    }

    // A crash can occur on either side of a checkpoint. Always reconcile the
    // files themselves; progress bytes alone never authorize a side effect.
    pub(super) fn mark(&mut self, step: u8) -> Result<(), String> {
        if step <= self.stage {
            return Ok(());
        }
        if step != self.stage + 1 || step > 3 {
            return Err(invalid_err().into());
        }
        self.file.seek(SeekFrom::End(0)).map_err(check_io)?;
        self.file.write_all(&[step]).map_err(check_io)?;
        self.file.sync_all().map_err(check_io)?;
        self.stage = step;
        Ok(())
    }

    pub(super) fn finish(self) -> Result<(), String> {
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        // SAFETY: this is our validated exclusive handle, not a re-open by
        // pathname. The fixed-size disposition structure lives through the call.
        unsafe {
            SetFileInformationByHandle(
                HANDLE(self.file.as_raw_handle()),
                FileDispositionInfo,
                (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                std::mem::size_of_val(&disposition) as u32,
            )
        }
        .map_err(|e| format!("{}{e}", crate::i18n::strings().retry_close_failed_prefix))
    }
}
