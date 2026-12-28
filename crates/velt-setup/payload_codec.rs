//! LZMS payload compression/decompression helpers for the installer payload.
use std::ffi::c_void;

const COMPRESS_ALGORITHM_LZMS: u32 = 5;

#[link(name = "cabinet")]
unsafe extern "system" {
    fn CreateDecompressor(
        algorithm: u32,
        allocation_routines: *const c_void,
        decompressor_handle: *mut *mut c_void,
    ) -> i32;
    fn Decompress(
        decompressor_handle: *mut c_void,
        compressed_data: *const c_void,
        compressed_data_size: usize,
        uncompressed_buffer: *mut c_void,
        uncompressed_buffer_size: usize,
        uncompressed_data_size: *mut usize,
    ) -> i32;
    fn CloseDecompressor(decompressor_handle: *mut c_void) -> i32;
}

struct DecompressorGuard(*mut c_void);

impl Drop for DecompressorGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: self.0 is a valid decompressor handle returned by CreateDecompressor.
            unsafe {
                CloseDecompressor(self.0);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayloadDecodeError {
    Empty,
    InitFailed,
    SizeMismatch { expected: usize, actual: usize },
}

impl std::fmt::Display for PayloadDecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => write!(f, "Embedded application payload is empty"),
            Self::InitFailed => write!(f, "Failed to initialize Windows LZMS decompressor"),
            Self::SizeMismatch { expected, actual } => write!(
                f,
                "Failed to decompress payload (expected {expected} bytes, got {actual} bytes)"
            ),
        }
    }
}

pub fn decompress_lzms(
    compressed: &[u8],
    expected_len: usize,
) -> Result<Vec<u8>, PayloadDecodeError> {
    if compressed.is_empty() || expected_len == 0 {
        return Err(PayloadDecodeError::Empty);
    }
    let mut handle: *mut c_void = std::ptr::null_mut();
    // SAFETY: handle receives the newly created LZMS decompressor handle.
    let ok = unsafe { CreateDecompressor(COMPRESS_ALGORITHM_LZMS, std::ptr::null(), &mut handle) };
    if ok == 0 || handle.is_null() {
        return Err(PayloadDecodeError::InitFailed);
    }
    let _guard = DecompressorGuard(handle);

    let mut out = vec![0u8; expected_len];
    let mut written = 0usize;
    // SAFETY: compressed and out are valid slices for their respective lengths.
    let ok = unsafe {
        Decompress(
            handle,
            compressed.as_ptr().cast(),
            compressed.len(),
            out.as_mut_ptr().cast(),
            out.len(),
            &mut written,
        )
    };
    if ok == 0 || written != expected_len {
        return Err(PayloadDecodeError::SizeMismatch {
            expected: expected_len,
            actual: written,
        });
    }
    Ok(out)
}
