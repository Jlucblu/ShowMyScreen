//! The graphics card's H.264 encoder through Media Foundation. Hardware encoders are asynchronous: they ask for
//! pictures and announce frames with events, which a thread of its own takes.
use super::windows_capture::{wide, Gpu};
use super::{Event, Sink};
use crate::annexb;
use crate::ltr::{Refs, PLACES};
use anyhow::{anyhow, bail, Context, Result};
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use ::windows::core::{Interface, GUID, PWSTR};
use ::windows::Win32::Foundation::LUID;
use ::windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use ::windows::Win32::Media::MediaFoundation::*;
use ::windows::Win32::System::Com::CoTaskMemFree;
use ::windows::Win32::System::Variant::VARIANT;

/// What the event thread and the capture thread share.
#[derive(Default)]
struct Shared {
    /// pictures the encoder asked for and did not get yet
    wanted: Mutex<u32>,
    more: Condvar,
    failed: Mutex<Option<String>>,
    last_bytes: AtomicUsize,
    /// pictures handed over whose frames have not come out yet
    inside: AtomicUsize,
    /// the frames kept for after a loss
    refs: Mutex<Refs>,
    /// a recovery frame came out as an ordinary one: only a keyframe helps now
    key_due: AtomicBool,
}

impl Shared {
    fn refs(&self) -> std::sync::MutexGuard<'_, Refs> {
        self.refs.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn wanted(&self) -> std::sync::MutexGuard<'_, u32> {
        self.wanted.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Media Foundation's encoders and events may be used from any thread.
struct Free<T>(T);
unsafe impl<T> Send for Free<T> {}

pub struct Encoder {
    transform: IMFTransform,
    codec: ICodecAPI,
    shared: Arc<Shared>,
    events: Option<std::thread::JoinHandle<()>>,
    last_time: i64,
    frame_time: i64,
    pub name: String,
    _manager: IMFDXGIDeviceManager,
}

fn set(codec: &ICodecAPI, what: &str, key: &GUID, v: VARIANT) {
    if let Err(e) = unsafe { codec.SetValue(key, &v) } {
        eprintln!("encoder: {what} refused ({e})"); // it works without, only not as well
    }
}

fn pair(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}

fn video_type(subtype: &GUID, (w, h): (u32, u32), fps: u32) -> Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, pair(w, h))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pair(fps, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
        t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
        t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
        Ok(t)
    }
}

/// The H.264 encoders of one graphics card, the best first.
fn encoders_of(card: LUID) -> Result<Vec<IMFActivate>> {
    let kind = |subtype| MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: subtype };
    let (from, to) = (kind(MFVideoFormat_NV12), kind(MFVideoFormat_H264));
    let mut id = [0u8; 8]; // a LUID as it lies in memory
    id[..4].copy_from_slice(&card.LowPart.to_ne_bytes());
    id[4..].copy_from_slice(&card.HighPart.to_ne_bytes());
    unsafe {
        let mut only = None;
        MFCreateAttributes(&mut only, 1)?;
        let only = only.context("no attributes")?;
        only.SetBlob(&MFT_ENUM_ADAPTER_LUID, &id)?;
        let (mut list, mut n) = (std::ptr::null_mut::<Option<IMFActivate>>(), 0);
        MFTEnum2(MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER, Some(&from), Some(&to), &only, &mut list, &mut n)?;
        let found = (0..n as usize).filter_map(|i| std::ptr::read(list.add(i))).collect();
        CoTaskMemFree(Some(list as *const _));
        Ok(found)
    }
}

fn name_of(a: &IMFActivate) -> String {
    let (mut p, mut n) = (PWSTR::null(), 0);
    unsafe {
        if a.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &mut p, &mut n).is_err() || p.is_null() {
            return "H.264 encoder".into();
        }
        let s = wide(std::slice::from_raw_parts(p.0, n as usize));
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

impl Encoder {
    pub fn new(gpu: &Gpu, card: LUID, size: (u32, u32), fps: u32, kbps: u32, sink: Arc<Sink>) -> Result<Encoder> {
        let mut why = anyhow!("this graphics card has no H.264 encoder");
        for a in encoders_of(card).context("looking for an H.264 encoder")? {
            let name = name_of(&a);
            match Self::start(gpu, &a, name.clone(), size, fps, kbps, sink.clone()) {
                Ok(e) => return Ok(e),
                Err(e) => why = e.context(name),
            }
        }
        Err(why)
    }

    fn start(gpu: &Gpu, a: &IMFActivate, name: String, size: (u32, u32), fps: u32, kbps: u32, sink: Arc<Sink>) -> Result<Encoder> {
        unsafe {
            let transform: IMFTransform = a.ActivateObject().context("starting it")?;
            let attributes = transform.GetAttributes()?;
            if attributes.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) == 0 {
                bail!("not an asynchronous encoder");
            }
            attributes.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
            let _ = attributes.SetUINT32(&MF_LOW_LATENCY, 1);

            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.context("no device manager")?;
            manager.ResetDevice(&gpu.device, token)?;
            transform.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize).context("giving it the graphics card")?;

            // before the types: some encoders read these only then
            let codec: ICodecAPI = transform.cast()?;
            set(&codec, "low latency", &CODECAPI_AVLowLatencyMode, true.into());
            set(&codec, "a constant bitrate", &CODECAPI_AVEncCommonRateControlMode, (eAVEncCommonRateControlMode_CBR.0 as u32).into());
            set(&codec, "the bitrate", &CODECAPI_AVEncCommonMeanBitRate, (kbps * 1000).into());
            set(&codec, "no B-frames", &CODECAPI_AVEncMPVDefaultBPictureCount, 0u32.into());
            set(&codec, "rare keyframes", &CODECAPI_AVEncMPVGOPSize, (fps * 60).into());

            // how many frames we keep, and 1 in the upper half: ours are used until we say otherwise
            let keeps = codec.SetValue(&CODECAPI_AVEncVideoLTRBufferControl, &(PLACES as u32 | 1 << 16).into()).is_ok();
            let name = if keeps { name + ", long-term references" } else { name };

            let out = video_type(&MFVideoFormat_H264, size, fps)?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, kbps * 1000)?;
            out.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            transform.SetOutputType(0, &out, 0).with_context(|| format!("H.264 {}x{}", size.0, size.1))?;
            transform.SetInputType(0, &video_type(&MFVideoFormat_NV12, size, fps)?, 0).context("NV12 pictures")?;

            let events: IMFMediaEventGenerator = transform.cast()?;
            let shared = Arc::new(Shared { refs: Mutex::new(Refs::new(keeps)), ..Shared::default() });
            let (t, s) = (Free((events, transform.clone())), shared.clone());
            let thread = std::thread::Builder::new().name("encoder".into()).spawn(move || {
                let t = t; // whole, not its parts: only the whole may cross threads
                let (events, transform) = t.0;
                if let Err(e) = take_events(&events, &transform, &s, &sink) {
                    *s.failed.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!("{e:#}"));
                    s.more.notify_all();
                }
            })?;
            // from here Drop stops the thread, also when the next lines fail
            let e = Encoder { transform, codec, shared, events: Some(thread), last_time: 0, frame_time: 10_000_000 / fps.max(1) as i64, name, _manager: manager };
            e.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            e.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(e)
        }
    }

    /// Waits until the encoder takes another picture. False: not within `d`.
    pub fn ready(&self, d: Duration) -> Result<bool> {
        let (n, _) = self.shared.more.wait_timeout_while(self.shared.wanted(), d, |n| *n == 0 && !self.has_failed()).unwrap_or_else(|e| e.into_inner());
        let ready = *n > 0;
        drop(n);
        match self.shared.failed.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            Some(e) => bail!("encoder: {e}"),
            None => Ok(ready),
        }
    }

    fn has_failed(&self) -> bool {
        self.shared.failed.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// The client showed the frame of this token.
    pub fn shown(&self, token: i64) {
        self.shared.refs().shown(token);
    }

    /// Whether a lost frame would cost only a small one now.
    pub fn can_recover(&self) -> bool {
        self.shared.refs().can_recover()
    }

    /// Whether a keyframe has to go next, once: a recovery frame did not become one.
    pub fn key_due(&self) -> bool {
        self.shared.key_due.swap(false, Ordering::SeqCst)
    }

    /// Hands over a picture; only after `ready` said true. `recover`: the client lost a frame.
    pub fn encode(&mut self, picture: &ID3D11Texture2D, capture_us: u64, keyframe: bool, recover: bool) -> Result<()> {
        // the time comes back with the frame: it carries the capture time (in 100 ns), always growing
        self.last_time = (capture_us as i64 * 10).max(self.last_time + 10);
        let mut order = self.shared.refs().plan(self.last_time, keyframe, recover);
        if let Some(places) = order.refer {
            // 1 in the upper half: the frames after it do not refer to what the client may have lost either
            if let Err(e) = unsafe { self.codec.SetValue(&CODECAPI_AVEncVideoUseLTRFrame, &(places | 1 << 16).into()) } {
                eprintln!("encoder: a long-term reference refused ({e}), keyframes instead");
                let mut refs = self.shared.refs();
                refs.give_up();
                order = refs.plan(self.last_time, true, false);
            }
        }
        if let Some(place) = order.mark {
            let _ = unsafe { self.codec.SetValue(&CODECAPI_AVEncVideoMarkLTRFrame, &place.into()) }; // again in half a second
        }
        if order.keyframe {
            set(&self.codec, "a keyframe", &CODECAPI_AVEncVideoForceKeyFrame, 1u32.into());
        }
        unsafe {
            let buffer = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, picture, 0, false)?;
            buffer.SetCurrentLength(buffer.cast::<IMF2DBuffer>()?.GetContiguousLength()?)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(self.last_time)?;
            sample.SetSampleDuration(self.frame_time)?;
            {
                let mut n = self.shared.wanted();
                *n = n.saturating_sub(1);
            }
            self.shared.inside.fetch_add(1, Ordering::SeqCst); // before: its frame may come at once
            self.transform.ProcessInput(0, &sample, 0).context("encoding")
        }
    }

    /// Whether a frame is still being made.
    pub fn working(&self) -> bool {
        self.shared.inside.load(Ordering::SeqCst) > 0
    }

    pub fn set_bitrate(&self, kbps: u32) {
        set(&self.codec, "the bitrate", &CODECAPI_AVEncCommonMeanBitRate, (kbps * 1000).into());
    }

    /// The size of the last frame out (for the refreshes of a still screen).
    pub fn last_bytes(&self) -> usize {
        self.shared.last_bytes.load(Ordering::Relaxed)
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        let ended = unsafe {
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
            let _ = self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            self.transform.cast::<IMFShutdown>().and_then(|s| s.Shutdown()) // ends the wait for events
        };
        match (ended, self.events.take()) {
            (Ok(()), Some(t)) => drop(t.join()),
            // the thread may wait for ever: left behind rather than the capture stuck with it
            (Err(e), _) => eprintln!("encoder: not shut down ({e})"),
            _ => {}
        }
    }
}

fn take_events(events: &IMFMediaEventGenerator, transform: &IMFTransform, shared: &Shared, sink: &Sink) -> Result<()> {
    let mut config: Option<(Vec<u8>, Vec<u8>)> = None; // the latest SPS and PPS
    loop {
        let e = match unsafe { events.GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(0)) } {
            Ok(e) => e,
            Err(e) if e.code() == MF_E_SHUTDOWN => return Ok(()),
            Err(e) => return Err(e).context("waiting for the encoder"),
        };
        let kind = unsafe { e.GetType() }? as i32;
        if kind == METransformNeedInput.0 {
            *shared.wanted() += 1;
            shared.more.notify_all();
        } else if kind == METransformHaveOutput.0 {
            if let Some(f) = take_frame(transform)? {
                let _ = shared.inside.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1));
                forward(transform, shared, sink, &mut config, &f);
            }
        } else if kind == MEError.0 {
            unsafe { e.GetStatus() }?.ok().context("the encoder stopped")?;
        }
    }
}

/// One frame as the encoder made it.
struct Out {
    /// Annex B
    data: Vec<u8>,
    time: i64,
    /// which long-term references it is and uses (ltr.rs)
    refs: Option<u32>,
}

fn take_frame(transform: &IMFTransform) -> Result<Option<Out>> {
    let mut out = [MFT_OUTPUT_DATA_BUFFER::default()];
    let mut status = 0;
    let done = unsafe { transform.ProcessOutput(0, &mut out, &mut status) };
    let [mut o] = out;
    let (sample, _events) = unsafe { (ManuallyDrop::take(&mut o.pSample), ManuallyDrop::take(&mut o.pEvents)) };
    match done {
        Ok(()) => {}
        Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
            unsafe { transform.SetOutputType(0, &transform.GetOutputAvailableType(0, 0)?, 0) }.context("the encoder's new format")?;
            return Ok(None);
        }
        Err(e) => return Err(e).context("taking a frame"),
    }
    let sample = sample.context("the encoder gave no frame")?;
    unsafe {
        let time = sample.GetSampleTime()?;
        let refs = sample.GetUINT32(&MFSampleExtension_LongTermReferenceFrameInfo).ok();
        let buffer = sample.ConvertToContiguousBuffer()?;
        let (mut p, mut n) = (std::ptr::null_mut(), 0);
        buffer.Lock(&mut p, None, Some(&mut n))?;
        let data = std::slice::from_raw_parts(p, n as usize).to_vec();
        buffer.Unlock()?;
        Ok(Some(Out { data, time, refs }))
    }
}

fn forward(transform: &IMFTransform, shared: &Shared, sink: &Sink, config: &mut Option<(Vec<u8>, Vec<u8>)>, out: &Out) {
    let mut p = annexb::picture(&out.data);
    if p.keyframe && p.sps.is_none() && config.is_none() {
        // not in the stream: in the output type then
        let h = annexb::picture(&sequence_header(transform).unwrap_or_default());
        (p.sps, p.pps) = (h.sps, h.pps);
    }
    if let (Some(sps), Some(pps)) = (p.sps, p.pps) {
        *config = Some((sps, pps));
    }
    if p.data.is_empty() {
        return;
    }
    // before every keyframe: a session may attach to a running stream at any moment, and the client builds its
    // decoder from them
    if let (true, Some((sps, pps))) = (p.keyframe, config.as_ref()) {
        sink.push_config(Event::Config { sps: sps.clone(), pps: pps.clone() });
    }
    shared.last_bytes.store(p.data.len(), Ordering::Relaxed);
    let made = {
        let mut refs = shared.refs();
        let made = refs.made(out.time, p.keyframe, out.refs);
        if made.refused {
            refs.give_up();
        }
        made
    };
    if made.refused {
        eprintln!("encoder: no recovery frame came out, keyframes instead from here on");
        shared.key_due.store(true, Ordering::SeqCst);
    }
    sink.push_frame(Event::Frame { data: p.data, capture_us: (out.time / 10).max(0) as u64, keyframe: p.keyframe, ltr: made.token, recovery: made.recovery });
}

fn sequence_header(transform: &IMFTransform) -> Result<Vec<u8>> {
    unsafe {
        let t = transform.GetOutputCurrentType(0)?;
        let mut b = vec![0u8; t.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER)? as usize];
        t.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut b, None)?;
        Ok(b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::now_us;
    use std::collections::BTreeMap;
    use std::sync::mpsc;
    use std::time::Instant;
    use ::windows::Win32::Graphics::Direct3D11::*;
    use ::windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_NV12, DXGI_SAMPLE_DESC};
    use ::windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    use ::windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};

    const SIZE: (u32, u32) = (1280, 960);

    /// A picture in which everything moves, so that a wrong reference shows.
    fn picture(gpu: &Gpu, n: u32) -> ID3D11Texture2D {
        let (w, h) = (SIZE.0 as usize, SIZE.1 as usize);
        let mut px = vec![128u8; w * h * 3 / 2];
        for y in 0..h {
            for x in 0..w {
                let (a, b) = (x + n as usize * 7, y + n as usize * 3);
                px[y * w + x] = 16 + ((a / 16 * 37 + b / 16 * 91) % 200) as u8;
            }
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: SIZE.0,
            Height: SIZE.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_NV12,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let data = D3D11_SUBRESOURCE_DATA { pSysMem: px.as_ptr().cast(), SysMemPitch: SIZE.0, SysMemSlicePitch: 0 };
        let mut t = None;
        unsafe { gpu.device.CreateTexture2D(&desc, Some(&data), Some(&mut t)) }.unwrap();
        t.unwrap()
    }

    /// Windows' own decoder on the processor: the pictures by their time.
    fn decode(units: &[(i64, Vec<u8>)]) -> BTreeMap<i64, Vec<u8>> {
        let mut pictures = BTreeMap::new();
        unsafe {
            let d: IMFTransform = CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER).unwrap();
            let _ = d.cast::<ICodecAPI>().map(|c| c.SetValue(&CODECAPI_AVLowLatencyMode, &true.into()));
            d.SetInputType(0, &video_type(&MFVideoFormat_H264, SIZE, 60).unwrap(), 0).unwrap();
            let choose = || {
                let t = (0..).map_while(|i| d.GetOutputAvailableType(0, i).ok()).find(|t| t.GetGUID(&MF_MT_SUBTYPE).is_ok_and(|g| g == MFVideoFormat_NV12)).unwrap();
                d.SetOutputType(0, &t, 0).unwrap();
            };
            choose();
            let mut take = || loop {
                let sample = MFCreateSample().unwrap();
                sample.AddBuffer(&MFCreateMemoryBuffer(d.GetOutputStreamInfo(0).unwrap().cbSize).unwrap()).unwrap();
                let mut out = [MFT_OUTPUT_DATA_BUFFER { pSample: ManuallyDrop::new(Some(sample)), ..Default::default() }];
                let done = d.ProcessOutput(0, &mut out, &mut 0);
                let [mut o] = out;
                let (sample, _events) = (ManuallyDrop::take(&mut o.pSample), ManuallyDrop::take(&mut o.pEvents));
                match done {
                    Ok(()) => {
                        let s = sample.unwrap();
                        let b = s.ConvertToContiguousBuffer().unwrap();
                        let (mut p, mut n) = (std::ptr::null_mut(), 0);
                        b.Lock(&mut p, None, Some(&mut n)).unwrap();
                        pictures.insert(s.GetSampleTime().unwrap(), std::slice::from_raw_parts(p, n as usize).to_vec());
                        b.Unlock().unwrap();
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => choose(),
                    Err(_) => return, // wants more
                }
            };
            for (time, data) in units {
                let b = MFCreateMemoryBuffer(data.len() as u32).unwrap();
                let mut p = std::ptr::null_mut();
                b.Lock(&mut p, None, None).unwrap();
                std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
                b.Unlock().unwrap();
                b.SetCurrentLength(data.len() as u32).unwrap();
                let s = MFCreateSample().unwrap();
                s.AddBuffer(&b).unwrap();
                s.SetSampleTime(*time).unwrap();
                let _ = d.ProcessInput(0, &s, 0); // refusing a frame whose reference is missing is its right
                take();
            }
            let _ = d.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0);
            take();
        }
        pictures
    }

    /// Whether recovery frames work on the graphics cards of this computer (on the Windows machine):
    ///   cargo test a_decoder_that_missed_frames -- --ignored --nocapture
    /// A decoder that missed the five frames before a recovery frame must show it and the frames after it exactly as
    /// one that got them all.
    #[test]
    #[ignore = "needs a real graphics card"]
    fn a_decoder_that_missed_frames_shows_the_same_after_a_recovery_frame() {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap();
        }
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.unwrap();
        let mut wrong = Vec::new();
        for a in 0.. {
            let Ok(card) = (unsafe { factory.EnumAdapters1(a) }) else { break };
            let d = unsafe { card.GetDesc1() }.unwrap();
            let name = wide(&d.Description);
            let sink = Arc::new(Sink::new());
            let (tx, rx) = mpsc::sync_channel(1024);
            sink.attach(tx);
            let mut e = match Gpu::of(&card).and_then(|g| Ok((Encoder::new(&g, d.AdapterLuid, SIZE, 60, 20_000, sink.clone())?, g))) {
                Ok((e, gpu)) => (e, gpu),
                Err(e) => {
                    println!("{name}: {e:#}");
                    continue;
                }
            };
            println!("{name}: {}", e.0.name);
            const LOST_BEFORE: [u32; 2] = [90, 200];
            let (mut all, mut some, mut recovered, mut sizes) = (Vec::new(), Vec::new(), Vec::new(), (0, 0));
            let mut config = Vec::new();
            for n in 0..260 {
                assert!(e.0.ready(Duration::from_secs(2)).unwrap(), "{name}: takes no more pictures");
                let start = now_us();
                let picture = picture(&e.1, n);
                e.0.encode(&picture, start, n == 0, LOST_BEFORE.contains(&n)).unwrap();
                // one at a time, as with a client that shows each frame at once
                let end = Instant::now() + Duration::from_secs(2);
                while let Ok(ev) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                    let start_code = [0, 0, 0, 1];
                    match ev {
                        Event::Config { sps, pps } => config = [&start_code[..], &sps, &start_code, &pps].concat(),
                        Event::Frame { data, capture_us, keyframe, ltr, recovery } => {
                            let mut unit = if keyframe { config.clone() } else { Vec::new() };
                            let mut rest = &data[..];
                            while let Some((len, tail)) = rest.split_first_chunk::<4>() {
                                let (u, next) = tail.split_at(u32::from_be_bytes(*len) as usize);
                                unit.extend_from_slice(&start_code);
                                unit.extend_from_slice(u);
                                rest = next;
                            }
                            let lost = LOST_BEFORE.iter().any(|b| (b - 5..*b).contains(&n));
                            if let (Some(t), false) = (ltr, lost) {
                                e.0.shown(t);
                            }
                            if keyframe {
                                sizes.0 = data.len();
                            }
                            if recovery {
                                sizes.1 = data.len();
                                recovered.push(n);
                            }
                            let time = capture_us as i64 * 10;
                            if !lost {
                                some.push((time, unit.clone()));
                            }
                            all.push((time, unit));
                            break;
                        }
                    }
                }
                std::thread::sleep(Duration::from_micros(4000u64.saturating_sub(now_us() - start)));
            }
            if recovered.is_empty() {
                println!("  no recovery frames: a lost frame costs a keyframe, as before");
                continue;
            }
            println!("  recovery frames at {recovered:?} of {LOST_BEFORE:?}; {} KB, a keyframe {} KB", sizes.1 / 1000, sizes.0 / 1000);
            let (whole, gaps) = (decode(&all), decode(&some));
            for n in &recovered {
                let from = all[*n as usize].0;
                let after: Vec<bool> = whole.range(from..).take(40).map(|(t, p)| gaps.get(t) == Some(p)).collect();
                let same = after.iter().filter(|s| **s).count();
                println!("  after frame {n}: {same} of {} pictures the same", after.len());
                if after.is_empty() || same < after.len() {
                    wrong.push(format!("{name}, frame {n}: {after:?}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
