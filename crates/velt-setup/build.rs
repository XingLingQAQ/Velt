//! Build script that packs installer payload/resources and embeds setup metadata.
use std::env;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::Command;

const COMPRESS_ALGORITHM_LZMS: u32 = 5;

#[link(name = "cabinet")]
unsafe extern "system" {
    fn CreateCompressor(
        algorithm: u32,
        allocation_routines: *const c_void,
        compressor_handle: *mut *mut c_void,
    ) -> i32;
    fn Compress(
        compressor_handle: *mut c_void,
        uncompressed_data: *const c_void,
        uncompressed_data_size: usize,
        compressed_buffer: *mut c_void,
        compressed_buffer_size: usize,
        compressed_data_size: *mut usize,
    ) -> i32;
    fn CloseCompressor(compressor_handle: *mut c_void) -> i32;
}

struct CompressorGuard(*mut c_void);

impl Drop for CompressorGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: self.0 is a valid compressor handle returned by CreateCompressor.
            unsafe {
                CloseCompressor(self.0);
            }
        }
    }
}

fn compress_lzms(raw: &[u8]) -> Vec<u8> {
    let mut handle: *mut c_void = std::ptr::null_mut();
    // SAFETY: handle receives the newly created LZMS compressor handle.
    let ok = unsafe { CreateCompressor(COMPRESS_ALGORITHM_LZMS, std::ptr::null(), &mut handle) };
    assert!(ok != 0 && !handle.is_null(), "CreateCompressor failed");
    let _guard = CompressorGuard(handle);

    let mut needed = 0usize;
    // SAFETY: Querying required compressed buffer size with null output buffer.
    unsafe {
        Compress(
            handle,
            raw.as_ptr().cast(),
            raw.len(),
            std::ptr::null_mut(),
            0,
            &mut needed,
        );
    }
    assert!(needed > 0, "Compress size query returned 0");

    let mut out = vec![0u8; needed];
    let mut written = 0usize;
    // SAFETY: out has capacity `needed` bytes and raw is valid for `raw.len()` bytes.
    let ok = unsafe {
        Compress(
            handle,
            raw.as_ptr().cast(),
            raw.len(),
            out.as_mut_ptr().cast(),
            out.len(),
            &mut written,
        )
    };
    assert!(ok != 0, "Compress failed");
    out.truncate(written);
    out
}

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(output) = Command::new("rc.exe").arg("/?").output()
        && (output.status.success() || !output.stdout.is_empty() || !output.stderr.is_empty())
    {
        return Some(PathBuf::from("rc.exe"));
    }
    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let Ok(entries) = std::fs::read_dir(kits_bin) else {
        return None;
    };
    let mut versions: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| p.join("x64").join("rc.exe").is_file())
        .collect();
    versions.sort();
    versions.pop().map(|p| p.join("x64").join("rc.exe"))
}

fn escape_path(p: &Path) -> String {
    p.canonicalize()
        .unwrap_or_else(|_| p.to_path_buf())
        .to_string_lossy()
        .replace("\\\\?\\", "")
        .replace('\\', "/")
}

#[path = "payload_codec.rs"]
mod payload_codec;

fn payload_matches(raw: &[u8], target_arch: &str, version: &str) -> bool {
    let machine = match target_arch {
        "x86_64" => 0x8664u16,
        "aarch64" => 0xaa64u16,
        _ => return false,
    };
    let Some(offset) = raw.get(60..64) else {
        return false;
    };
    let pe = u32::from_le_bytes(offset.try_into().unwrap()) as usize;
    let marker = |value: &str| raw.windows(value.len()).any(|x| x == value.as_bytes());
    raw.starts_with(b"MZ")
        && raw.get(pe..).is_some_and(|h| {
            h.starts_with(b"PE\0\0") && h.get(4..6) == Some(&machine.to_le_bytes())
        })
        && marker("name=\"Velt.TaskManager\"")
        && marker(&format!("version=\"{version}.0\""))
        && marker("level=\"asInvoker\"")
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    println!("cargo:rerun-if-env-changed=VELT_PAYLOAD_PATH");
    let input = env::var_os("VELT_PAYLOAD_PATH").map(PathBuf::from);
    let is_release = env::var("PROFILE").as_deref() == Ok("release");
    assert!(
        !is_release || input.is_some(),
        "Release setup requires VELT_PAYLOAD_PATH pointing to the freshly built velt.exe; no target-directory fallback"
    );
    println!("cargo:rerun-if-changed=payload_codec.rs");
    let embedded_rs = out_dir.join("embedded_payload.rs");
    if let Some(velt_exe) = input {
        assert!(
            velt_exe.is_absolute() && velt_exe.is_file(),
            "VELT_PAYLOAD_PATH must identify an existing absolute file"
        );
        println!("cargo:rerun-if-changed={}", velt_exe.display());
        let raw_bytes = std::fs::read(&velt_exe).expect("failed to read velt.exe");
        assert!(
            payload_matches(
                &raw_bytes,
                &env::var("CARGO_CFG_TARGET_ARCH").unwrap(),
                env!("CARGO_PKG_VERSION")
            ),
            "Payload must match Velt product, target architecture, version and asInvoker manifest"
        );
        let compressed = compress_lzms(&raw_bytes);
        let decoded = payload_codec::decompress_lzms(&compressed, raw_bytes.len())
            .expect("LZMS verification failed");
        assert!(
            decoded == raw_bytes,
            "Payload differs after LZMS round trip"
        );
        let compressed_path = out_dir.join("velt.exe.lzms");
        std::fs::write(&compressed_path, &compressed).expect("failed to write velt.exe.lzms");
        let escaped = escape_path(&compressed_path);
        let raw_len = raw_bytes.len();
        let code = format!(
            "pub const HAS_EMBEDDED_VELT: bool = true;\npub const VELT_EXE_RAW_LEN: usize = {raw_len};\npub static VELT_EXE_COMPRESSED: &[u8] = include_bytes!(\"{escaped}\");\n"
        );
        std::fs::write(&embedded_rs, code).unwrap();
    } else {
        let code = "pub const HAS_EMBEDDED_VELT: bool = false;\npub const VELT_EXE_RAW_LEN: usize = 0;\npub static VELT_EXE_COMPRESSED: &[u8] = &[];\n";
        std::fs::write(&embedded_rs, code).unwrap();
    }

    let ico_path = manifest_dir
        .join("..")
        .join("..")
        .join("assets")
        .join("velt.ico");
    let manifest_path = manifest_dir.join("velt-setup.manifest");
    println!("cargo:rerun-if-changed={}", ico_path.display());
    println!("cargo:rerun-if-changed={}", manifest_path.display());

    let has_ico = ico_path.is_file();
    assert!(
        !is_release || (has_ico && manifest_path.is_file()),
        "Release setup resources missing"
    );
    let has_manifest = manifest_path.is_file() && is_release;
    if !has_ico && !has_manifest {
        return;
    }

    let Some(rc_exe) = find_rc_exe() else {
        assert!(!is_release, "Release setup needs Windows SDK rc.exe");
        println!("cargo:warning=rc.exe not found; skipping Windows resource embedding");
        return;
    };

    let rc_file = out_dir.join("velt-setup.rc");
    let res_file = out_dir.join("velt-setup.res");

    let mut rc_script = String::new();
    if has_ico {
        rc_script.push_str(&format!("1 ICON \"{}\"\n", escape_path(&ico_path)));
    }
    if has_manifest {
        rc_script.push_str(&format!("1 24 \"{}\"\n", escape_path(&manifest_path)));
    }
    std::fs::write(&rc_file, rc_script).unwrap();

    let status = Command::new(rc_exe)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_file)
        .arg(&rc_file)
        .status()
        .expect("failed to run rc.exe");
    assert!(status.success(), "rc.exe failed");
    // Link only into the `velt-setup` binary so `cargo test` runs without UAC elevation.
    println!("cargo:rustc-link-arg-bin=velt-setup={}", res_file.display());
}
