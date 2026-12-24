//! Stub for Linux/Windows until adapters exist:
//! Windows — IddCx driver + DXGI Desktop Duplication + Media Foundation/NVENC + SendInput.
pub use super::mdns::advertise;
use super::{AudioCapture, AudioPacket, Display, DisplayOptions};
use std::sync::mpsc::SyncSender;
use anyhow::{bail, Result};
use std::sync::OnceLock;
use std::time::Instant;

pub fn now_us() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_micros() as u64
}

pub fn run_main_loop() -> ! {
    loop {
        std::thread::park();
    }
}

pub fn is_app_bundle() -> bool {
    false
}

pub fn start_app_mode() -> Result<()> {
    Ok(())
}

pub fn run_app() -> ! {
    run_main_loop()
}

pub fn set_status(_s: super::Status) {}

pub fn ask_pairing(_peer: &str, _code: &str, _over: &std::sync::atomic::AtomicBool) -> bool {
    false
}

/// Whether show_pairing_code and ask_pairing show the code; until they do, it goes to the log.
pub const CODE_ON_SCREEN: bool = false;

/// The code for an iPad that waits for it, on the screen until hide_pairing_code gets the number returned
/// (GUI only). Several iPads may wait at once, each with a code of its own.
pub fn show_pairing_code(_peer: &str, _code: &str) -> u32 {
    0
}
pub fn hide_pairing_code(_window: u32) {}

pub fn create_display(_o: &DisplayOptions) -> Result<Box<dyn Display>> {
    bail!("no host adapter for {} yet", std::env::consts::OS)
}

pub fn start_audio(_muted: bool, _tx: SyncSender<AudioPacket>) -> Result<Box<dyn AudioCapture>> {
    bail!("no audio capture for {} yet", std::env::consts::OS)
}

