//! Embedded installer payload access and extraction helpers.
#[cfg(test)]
use std::ffi::c_void;

include!(concat!(env!("OUT_DIR"), "/embedded_payload.rs"));

use super::payload_codec::{PayloadDecodeError, decompress_lzms};
#[cfg(test)]
const COMPRESS_ALGORITHM_LZMS: u32 = 5;

pub fn decompress_velt_exe() -> Result<Vec<u8>, String> {
    let s = crate::i18n::strings();
    if !HAS_EMBEDDED_VELT || VELT_EXE_COMPRESSED.is_empty() {
        return Err(s.payload_missing_velt.to_string());
    }
    decompress_lzms(VELT_EXE_COMPRESSED, VELT_EXE_RAW_LEN).map_err(|err| match err {
        PayloadDecodeError::Empty => s.payload_empty.to_string(),
        PayloadDecodeError::InitFailed => s.payload_lzms_init_failed.to_string(),
        PayloadDecodeError::SizeMismatch { expected, actual } => format!(
            "{}{expected}{}{actual}{}",
            s.payload_decompress_failed_prefix,
            s.payload_decompress_failed_mid,
            s.payload_decompress_failed_suffix
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn compress_lzms_for_test(raw: &[u8]) -> Vec<u8> {
        let mut handle: *mut c_void = std::ptr::null_mut();
        // SAFETY: handle receives the newly created LZMS compressor handle.
        let ok =
            unsafe { CreateCompressor(COMPRESS_ALGORITHM_LZMS, std::ptr::null(), &mut handle) };
        assert!(ok != 0 && !handle.is_null());
        let _guard = CompressorGuard(handle);

        let mut needed = 0usize;
        // SAFETY: Querying required buffer size with null output buffer.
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
        assert!(ok != 0);
        out.truncate(written);
        out
    }

    #[test]
    fn lzms_roundtrip_is_byte_identical() {
        let mut sample = Vec::with_capacity(128 * 1024);
        for i in 0u32..32_768 {
            sample.extend_from_slice(&i.wrapping_mul(2654435761).to_le_bytes());
        }
        let compressed = compress_lzms_for_test(&sample);
        let restored = decompress_lzms(&compressed, sample.len()).expect("decompress must succeed");
        assert_eq!(restored, sample);
    }

    #[test]
    fn embedded_payload_decompresses_when_present() {
        if HAS_EMBEDDED_VELT {
            let restored = decompress_velt_exe().expect("embedded payload must decompress");
            assert_eq!(restored.len(), VELT_EXE_RAW_LEN);
            assert_eq!(&restored[..2], b"MZ");
        }
    }
}
