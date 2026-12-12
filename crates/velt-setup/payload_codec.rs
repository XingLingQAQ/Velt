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

pub fn decompress_lzms(compressed: &[u8], expected_len: usize) -> Result<Vec<u8>, String> {
    if compressed.is_empty() || expected_len == 0 {
        return Err("内嵌程序负载为空".to_string());
    }
    let mut handle: *mut c_void = std::ptr::null_mut();
    // SAFETY: handle receives the newly created LZMS decompressor handle.
    let ok = unsafe { CreateDecompressor(COMPRESS_ALGORITHM_LZMS, std::ptr::null(), &mut handle) };
    if ok == 0 || handle.is_null() {
        return Err("初始化 Windows LZMS 解压器失败".to_string());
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
        return Err(format!(
            "解压程序负载失败（期望 {expected_len} 字节，实际 {written} 字节）"
        ));
    }
    Ok(out)
}
