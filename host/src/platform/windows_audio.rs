//! System sound on Windows: what the programs play, taken from them and not from an output device (process loopback,
//! Windows 10 2004 and later). So it does not depend on which output is in use, and is meant to go on while that output is
//! muted; with a loopback of the device itself some drivers give silence then.

/// What the default output says while the sound plays on the iPad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Check {
    Silent,
    /// another output became the default (headphones, HDMI): mute it as well
    New,
    /// the user turned the sound on here: it plays here from now on, not on both
    TurnedOn,
}

/// `silent`: the outputs found or made silent since the sound went to the iPad.
pub fn check(silent: &[String], output: &str, muted: bool) -> Check {
    match (muted, silent.iter().any(|s| s == output)) {
        (true, _) => Check::Silent,
        (false, true) => Check::TurnedOn,
        (false, false) => Check::New,
    }
}

/// Whole packets of `size` bytes out of what has gathered; the rest waits for more.
pub fn packets(gathered: &mut Vec<u8>, size: usize) -> Vec<Vec<u8>> {
    let whole = gathered.len() / size * size;
    let rest = gathered.split_off(whole);
    std::mem::replace(gathered, rest).chunks(size).map(<[u8]>::to_vec).collect()
}

#[cfg(windows)]
pub use system::*;

#[cfg(windows)]
mod system {
    use super::*;
    use crate::platform::{AudioCapture, AudioPacket};
    use ::windows::core::{implement, w, Interface, Owned, Ref, HRESULT, HSTRING};
    use ::windows::Win32::Foundation::HANDLE;
    use ::windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use ::windows::Win32::Media::Audio::*;
    use ::windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use ::windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, BLOB, CLSCTX_ALL, COINIT_MULTITHREADED};
    use ::windows::Win32::System::Threading::{AvSetMmThreadCharacteristicsW, CreateEventW, WaitForSingleObject};
    use ::windows::Win32::System::Variant::VT_BLOB;
    use anyhow::{anyhow, Context, Result};
    use std::mem::ManuallyDrop;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{channel, Sender, SyncSender};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    const RATE: u32 = 48000;
    const CHANNELS: u8 = 2;
    const FRAME: usize = CHANNELS as usize * 2;
    /// 5 ms, as on the other computers: fits into one datagram uncompressed too
    const PACKET: usize = RATE as usize / 200 * FRAME;

    // ---------- muting this computer ----------

    /// The outputs we muted, by their ids; also in a file: Windows keeps an output muted when the host is killed.
    static MUTED_BY_US: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn muted_by_us() -> std::sync::MutexGuard<'static, Vec<String>> {
        MUTED_BY_US.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn kept_path() -> PathBuf {
        crate::secure::config_dir().join("muted-outputs")
    }

    fn keep(ids: &[String]) {
        let path = kept_path();
        if ids.is_empty() {
            let _ = std::fs::remove_file(path);
            return;
        }
        let _ = path.parent().map(std::fs::create_dir_all);
        if let Err(e) = std::fs::write(&path, ids.join("\n")) {
            eprintln!("audio: {}: {e}", path.display());
        }
    }

    fn devices() -> Result<IMMDeviceEnumerator> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED); // any thread may come here
            Ok(CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?)
        }
    }

    /// The default output's id; None: this computer has none.
    fn default_output() -> Option<String> {
        unsafe {
            let id = devices().ok()?.GetDefaultAudioEndpoint(eRender, eConsole).ok()?.GetId().ok()?;
            let s = id.to_string().ok();
            CoTaskMemFree(Some(id.as_ptr().cast()));
            s
        }
    }

    fn volume(id: &str) -> Result<IAudioEndpointVolume> {
        Ok(unsafe { devices()?.GetDevice(&HSTRING::from(id))?.Activate(CLSCTX_ALL, None)? })
    }

    fn is_muted(id: &str) -> Result<bool> {
        Ok(unsafe { volume(id)?.GetMute() }?.as_bool())
    }

    fn set_muted(id: &str, on: bool) -> Result<()> {
        Ok(unsafe { volume(id)?.SetMute(on, std::ptr::null()) }?)
    }

    /// Mutes the default output unless the user has already; either way it counts as silent from now on.
    fn silence(silent: &mut Vec<String>) {
        let Some(id) = default_output() else { return };
        match is_muted(&id) {
            Ok(true) => {}
            Ok(false) => {
                let mut ours = muted_by_us();
                ours.push(id.clone());
                keep(&ours); // first: the host may be killed at any moment
                if let Err(e) = set_muted(&id, true) {
                    eprintln!("audio: this computer cannot be muted: {e:#}");
                    ours.pop();
                    keep(&ours);
                }
            }
            Err(e) => eprintln!("audio: whether this computer is muted: {e:#}"),
        }
        silent.push(id);
    }

    /// Unmutes what we muted; an output that is unplugged now waits for the next time.
    pub fn unmute_ours() {
        let mut ours = muted_by_us();
        if !ours.is_empty() {
            ours.retain(|id| set_muted(id, false).is_err());
            keep(&ours);
        }
    }

    /// At the start: a host that was killed left them muted.
    pub fn unmute_left() {
        let left = std::fs::read_to_string(kept_path()).unwrap_or_default();
        muted_by_us().extend(left.lines().filter(|l| !l.is_empty()).map(str::to_string));
        unmute_ours();
    }

    // ---------- the capture ----------

    #[implement(IActivateAudioInterfaceCompletionHandler)]
    struct Done(Sender<()>);

    impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
        fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> ::windows::core::Result<()> {
            let _ = self.0.send(());
            Ok(())
        }
    }

    struct Tap {
        client: IAudioClient,
        capture: IAudioCaptureClient,
        ready: Owned<HANDLE>,
    }

    impl Tap {
        /// The sound of every program but `except` and those it started.
        fn open(except: u32) -> Result<Tap> {
            let mut params = AUDIOCLIENT_ACTIVATION_PARAMS { ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, ..Default::default() };
            params.Anonymous.ProcessLoopbackParams = AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS { TargetProcessId: except, ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE };
            // not dropped: dropping a PROPVARIANT frees the memory it points to, which is ours
            let mut how = ManuallyDrop::new(PROPVARIANT::default());
            let (tell, done) = channel();
            let handler: IActivateAudioInterfaceCompletionHandler = Done(tell).into();
            unsafe {
                let v = &mut *how.Anonymous.Anonymous;
                v.vt = VT_BLOB;
                v.Anonymous.blob = BLOB { cbSize: size_of_val(&params) as u32, pBlobData: (&raw mut params).cast() };
                let op = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&raw const *how), &handler)
                    .context("the sound of the programs (needs Windows 10 2004 or later)")?;
                done.recv_timeout(Duration::from_secs(5)).map_err(|_| anyhow!("Windows did not open the sound of the programs within 5 s"))?;
                let (mut result, mut client) = (HRESULT(0), None);
                op.GetActivateResult(&mut result, &mut client)?;
                result.ok().context("the sound of the programs (needs Windows 10 2004 or later)")?;
                let client: IAudioClient = client.context("no audio client")?.cast()?;
                let format = WAVEFORMATEX {
                    wFormatTag: WAVE_FORMAT_PCM as u16,
                    nChannels: CHANNELS as u16,
                    nSamplesPerSec: RATE,
                    nAvgBytesPerSec: RATE * FRAME as u32,
                    nBlockAlign: FRAME as u16,
                    wBitsPerSample: 16,
                    cbSize: 0,
                };
                let flags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM;
                // 200 ms of room, not of delay: a packet is taken as soon as it is there
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 2_000_000, 0, &format, None).context("the sound's format")?;
                let ready = Owned::new(CreateEventW(None, false, false, None)?);
                client.SetEventHandle(*ready)?;
                let capture = client.GetService()?;
                client.Start()?;
                Ok(Tap { client, capture, ready })
            }
        }

        /// Waits up to 100 ms for sound and adds all there is.
        fn read(&self, into: &mut Vec<u8>) -> Result<()> {
            unsafe {
                WaitForSingleObject(*self.ready, 100);
                while self.capture.GetNextPacketSize()? > 0 {
                    let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                    self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                    let n = frames as usize * FRAME;
                    if data.is_null() || flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                        into.resize(into.len() + n, 0);
                    } else {
                        into.extend_from_slice(std::slice::from_raw_parts(data, n));
                    }
                    self.capture.ReleaseBuffer(frames)?;
                }
            }
            Ok(())
        }
    }

    impl Drop for Tap {
        fn drop(&mut self) {
            let _ = unsafe { self.client.Stop() };
        }
    }

    struct WinAudio {
        stop: Arc<AtomicBool>,
        muted: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    pub fn start_audio(muted: bool, tx: SyncSender<AudioPacket>) -> Result<Box<dyn AudioCapture>> {
        start_except(std::process::id(), muted, tx)
    }

    fn start_except(except: u32, muted: bool, tx: SyncSender<AudioPacket>) -> Result<Box<dyn AudioCapture>> {
        let (stop, muted) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(muted)));
        let (started, wait) = channel();
        let thread = {
            let (stop, muted) = (stop.clone(), muted.clone());
            std::thread::Builder::new().name("audio".into()).spawn(move || {
                let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                match Tap::open(except) {
                    Ok(tap) => {
                        let _ = started.send(Ok(()));
                        run(tap, except, &stop, &muted, &tx);
                    }
                    Err(e) => drop(started.send(Err(e))),
                }
            })?
        };
        let a = WinAudio { stop, muted, thread: Some(thread) }; // stops the thread if the start failed
        wait.recv().map_err(|_| anyhow!("the sound's thread ended"))??;
        Ok(Box::new(a))
    }

    fn run(tap: Tap, except: u32, stop: &AtomicBool, muted: &AtomicBool, tx: &SyncSender<AudioPacket>) {
        let mut task = 0;
        if let Err(e) = unsafe { AvSetMmThreadCharacteristicsW(w!("Audio"), &mut task) } {
            eprintln!("audio: ordinary priority only: {e}");
        }
        eprintln!("audio: {RATE} Hz, {CHANNELS} ch, computer {}", if muted.load(Ordering::SeqCst) { "muted" } else { "playing" });
        let (mut tap, mut gathered) = (Some(tap), Vec::new());
        let (mut is_silent, mut silent) = (false, Vec::new());
        let (mut looked, mut tried) = (Instant::now(), Instant::now());
        while !stop.load(Ordering::SeqCst) {
            let want = muted.load(Ordering::SeqCst);
            if want != is_silent {
                is_silent = want;
                silent.clear();
                if want { silence(&mut silent) } else { unmute_ours() }
            }
            if is_silent && looked.elapsed() >= Duration::from_secs(1) {
                looked = Instant::now();
                watch(&mut silent);
            }
            match tap.as_ref().map(|t| t.read(&mut gathered)) {
                Some(Ok(())) => {
                    for pcm in packets(&mut gathered, PACKET) {
                        let _ = tx.try_send(AudioPacket { pcm, rate: RATE, channels: CHANNELS });
                    }
                }
                Some(Err(e)) => {
                    eprintln!("audio: interrupted: {e:#}");
                    tap = None;
                    gathered.clear();
                }
                // the sound service restarts: once a second until it is back
                None => {
                    std::thread::sleep(Duration::from_millis(100));
                    if tried.elapsed() >= Duration::from_secs(1) {
                        tried = Instant::now();
                        tap = Tap::open(except).ok();
                        if tap.is_some() {
                            eprintln!("audio: again");
                        }
                    }
                }
            }
        }
        unmute_ours();
    }

    /// Has the user turned the sound on here, or has another output taken over?
    fn watch(silent: &mut Vec<String>) {
        let Some(id) = default_output() else { return };
        let Ok(muted) = is_muted(&id) else { return };
        match check(silent, &id, muted) {
            Check::Silent => {}
            Check::New => {
                eprintln!("audio: another output on this computer: muted as well");
                silence(silent);
            }
            Check::TurnedOn => {
                use crate::protocol::AudioMode::Computer;
                if crate::session::AUDIO_SWITCH.get() != Computer {
                    eprintln!("audio: turned on at this computer: playing here, not on the iPad");
                    crate::session::AUDIO_SWITCH.set(Computer); // the session applies it and tells the iPad
                }
            }
        }
    }

    impl AudioCapture for WinAudio {
        fn set_local_muted(&self, muted: bool) {
            self.muted.store(muted, Ordering::SeqCst);
        }
    }

    impl Drop for WinAudio {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use ::windows::core::PCWSTR;

        /// A quiet 440 Hz tone, 0.1 s of it to be repeated, as a WAV file.
        fn tone() -> Vec<u8> {
            let pcm: Vec<u8> = (0..4800)
                .map(|i| ((i as f64 * 440.0 / 48000.0 * std::f64::consts::TAU).sin() * 1600.0) as i16)
                .flat_map(i16::to_le_bytes)
                .collect();
            let mut f = Vec::new();
            f.extend(b"RIFF");
            f.extend((36 + pcm.len() as u32).to_le_bytes());
            f.extend(b"WAVEfmt ");
            f.extend(16u32.to_le_bytes());
            f.extend([1u16, 1].map(u16::to_le_bytes).concat());
            f.extend([48000u32, 96000].map(u32::to_le_bytes).concat());
            f.extend([2u16, 16].map(u16::to_le_bytes).concat());
            f.extend(b"data");
            f.extend((pcm.len() as u32).to_le_bytes());
            f.extend(pcm);
            f
        }

        /// The real sound, without an iPad (on the Windows machine, the sound on, no host running). A quiet tone is heard for a
        /// second, then it must go on for us while the speakers are silent:
        ///   cargo test the_sound_is_taken_while_the_speakers_are_silent -- --ignored --nocapture
        #[test]
        #[ignore = "plays a tone and mutes the real output for a moment"]
        fn the_sound_is_taken_while_the_speakers_are_silent() {
            let output = default_output().expect("an output");
            assert!(!is_muted(&output).unwrap(), "turn the sound on first");
            // the tone is played by this very process: leave out another one
            let mut other = std::process::Command::new("ping").args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
            let wav = tone();
            assert!(unsafe { PlaySoundW(PCWSTR(wav.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_LOOP) }.as_bool());
            let (tx, rx) = std::sync::mpsc::sync_channel::<AudioPacket>(64);
            let a = start_except(other.id(), false, tx).unwrap();
            let peak = |what: &str| {
                let (mut top, mut n, end) = (0, 0, Instant::now() + Duration::from_secs(1));
                while let Ok(p) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                    n += 1;
                    top = p.pcm.as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s).unsigned_abs()).max().unwrap_or(0).max(top);
                }
                println!("{what}: {n} packets in a second (200 expected), peak {top}");
                top
            };
            peak("starting");
            let heard = peak("speakers on");
            a.set_local_muted(true);
            std::thread::sleep(Duration::from_millis(300));
            let silent = is_muted(&output).unwrap();
            peak("muting");
            let unheard = peak("speakers muted");
            drop(a);
            let back = !is_muted(&output).unwrap();
            let _ = unsafe { PlaySoundW(PCWSTR::null(), None, SND_ASYNC) };
            let _ = other.kill();
            assert!(heard > 100, "the tone was not taken");
            assert!(silent && back, "muted: {silent}, on again: {back}");
            assert!(unheard > heard / 2, "muting the speakers silences the iPad too");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_output_we_know_as_silent_was_turned_on() {
        let silent = ["speakers".to_string()];
        assert_eq!(check(&silent, "speakers", true), Check::Silent);
        assert_eq!(check(&silent, "speakers", false), Check::TurnedOn);
        assert_eq!(check(&silent, "headphones", false), Check::New);
        assert_eq!(check(&silent, "headphones", true), Check::Silent, "the user muted it: stays so afterwards");
    }

    #[test]
    fn sound_goes_out_in_whole_packets() {
        let mut g: Vec<u8> = (0..10).collect();
        assert_eq!(packets(&mut g, 4), [vec![0, 1, 2, 3], vec![4, 5, 6, 7]]);
        assert_eq!(g, [8, 9]);
        assert!(packets(&mut g, 4).is_empty());
        g.extend([10, 11]);
        assert_eq!(packets(&mut g, 4), [vec![8, 9, 10, 11]]);
        assert!(g.is_empty());
    }
}
