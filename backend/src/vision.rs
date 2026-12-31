use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
pub struct TextRegion {
    pub text: String,
    pub confidence: f32,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[cfg(target_os = "macos")]
pub fn recognize(image: &[u8]) -> Result<Vec<TextRegion>> {
    use anyhow::{Context, ensure};
    use std::ffi::{CStr, c_char};

    unsafe extern "C" {
        fn harness_recognize_text(image: *const u8, length: usize) -> *mut c_char;
        fn harness_free_text(buffer: *mut c_char);
    }

    // Vision reads this slice synchronously. The returned JSON is separately allocated.
    let buffer = unsafe { harness_recognize_text(image.as_ptr(), image.len()) };
    ensure!(!buffer.is_null(), "Apple Vision could not read the image");
    let result = unsafe { serde_json::from_slice(CStr::from_ptr(buffer).to_bytes()) };
    unsafe { harness_free_text(buffer) };
    result.context("invalid result from Apple Vision")
}

#[cfg(not(target_os = "macos"))]
pub fn recognize(_: &[u8]) -> Result<Vec<TextRegion>> {
    anyhow::bail!("Screen text recognition requires macOS")
}
