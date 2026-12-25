//! The computer's own screen as NV12 pictures of the stream's size: Desktop Duplication, the mouse pointer drawn in
//! (windows_cursor.rs), scaled and converted by the graphics card's video processor.
use super::windows_cursor::{self as cursor, Kind, Shape, Turn};
use super::windows::{counter_us, now_us};
use super::windows_display::is_virtual;
use anyhow::{anyhow, bail, Context, Result};
use std::mem::ManuallyDrop;
use ::windows::core::Interface;
use ::windows::Win32::Foundation::{HMODULE, LUID, RECT};
use ::windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use ::windows::Win32::Graphics::Direct3D11::*;
use ::windows::Win32::Graphics::Dxgi::Common::*;
use ::windows::Win32::Graphics::Dxgi::*;

pub fn wide(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())])
}

/// A screen on the desktop and the graphics card it hangs on.
pub struct Output {
    adapter: IDXGIAdapter1,
    output: IDXGIOutput1,
    pub card: String,
    pub luid: LUID,
    pub name: String,
    /// its upper left corner on the desktop
    pub at: (i32, i32),
    pub size: (u32, u32),
    pub turn: Turn,
}

/// The screen of that name (\\.\DISPLAY5); None: the computer's main one (at 0, 0), or the first there is, the
/// driver's own only where there is no other.
pub fn output(name: Option<&str>) -> Result<Output> {
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.context("DXGI")?;
    let (mut first, mut last) = (None, None);
    for a in 0.. {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(a) }) else { break };
        let card = unsafe { adapter.GetDesc1() }?;
        for o in 0.. {
            let Ok(output) = (unsafe { adapter.EnumOutputs(o) }) else { break };
            let d = unsafe { output.GetDesc() }?;
            if !d.AttachedToDesktop.as_bool() {
                continue;
            }
            let r = d.DesktopCoordinates;
            let found = Output {
                adapter: adapter.clone(),
                output: output.cast()?,
                card: wide(&card.Description),
                luid: card.AdapterLuid,
                name: wide(&d.DeviceName),
                at: (r.left, r.top),
                size: ((r.right - r.left) as u32, (r.bottom - r.top) as u32),
                turn: match d.Rotation {
                    DXGI_MODE_ROTATION_ROTATE90 => Turn::Right,
                    DXGI_MODE_ROTATION_ROTATE180 => Turn::Half,
                    DXGI_MODE_ROTATION_ROTATE270 => Turn::Left,
                    _ => Turn::No,
                },
            };
            match name {
                Some(n) if n == found.name => return Ok(found),
                Some(_) => {}
                None if is_virtual(&found.name) => last = Some(found),
                None if found.at == (0, 0) => return Ok(found),
                None => drop(first.get_or_insert(found)),
            }
        }
    }
    first.or(last).ok_or_else(|| anyhow!("{} is not on the desktop", name.unwrap_or("a screen")))
}

#[derive(Clone)]
pub struct Gpu {
    pub device: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
}

impl Gpu {
    pub fn on(o: &Output) -> Result<Gpu> {
        Self::of(&o.adapter).with_context(|| format!("Direct3D 11 on {}", o.card))
    }

    pub fn of(card: &IDXGIAdapter1) -> Result<Gpu> {
        let (mut device, mut ctx) = (None, None);
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
        unsafe { D3D11CreateDevice(card, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut ctx)) }?;
        let gpu = Gpu { device: device.context("no device")?, ctx: ctx.context("no device context")? };
        // the encoder uses the device from threads of its own
        let _ = unsafe { gpu.ctx.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true) };
        Ok(gpu)
    }

    fn texture(&self, (w, h): (u32, u32), format: DXGI_FORMAT, usage: D3D11_USAGE, bind: D3D11_BIND_FLAG, cpu: D3D11_CPU_ACCESS_FLAG) -> Result<ID3D11Texture2D> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: usage,
            BindFlags: bind.0 as u32,
            CPUAccessFlags: cpu.0 as u32,
            MiscFlags: 0,
        };
        let mut t = None;
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut t)) }.with_context(|| format!("a {w}x{h} texture"))?;
        t.context("no texture")
    }
}

#[derive(PartialEq)]
pub enum Got {
    Nothing,
    /// the picture or the pointer changed
    Change,
    /// Windows took the duplication back (a mode change, a full-screen program, the lock screen): open it again
    Lost,
}

pub struct Screen {
    gpu: Gpu,
    dup: IDXGIOutputDuplication,
    /// as it stands on the desktop; the pictures are the panel's (turn)
    pub size: (u32, u32),
    pub turn: Turn,
    /// the screen without the pointer; pointer moves need it again
    clean: ID3D11Texture2D,
    /// with the pointer: what goes out
    shown: ID3D11Texture2D,
    has_picture: bool,
    /// when the screen or the pointer last changed (now_us)
    changed_us: u64,
    /// the pictures that came since `new_picture` was asked: how many and when the last one was shown
    fresh: Option<(u64, u32)>,
    pointer: Option<Shape>,
    at: (i32, i32),
    visible: bool,
    /// for reading back what is under the pointer
    under: Option<(ID3D11Texture2D, (u32, u32))>,
}

impl Screen {
    pub fn open(gpu: &Gpu, o: &Output) -> Result<Screen> {
        let dup = unsafe { o.output.DuplicateOutput(&gpu.device) }.context("Desktop Duplication")?;
        let (size, turn) = (o.size, o.turn);
        let picture = || gpu.texture(turn.size(size), DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_FLAG(0));
        Ok(Screen { gpu: gpu.clone(), dup, size, turn, clean: picture()?, shown: picture()?, has_picture: false, changed_us: 0, fresh: None, pointer: None, at: (0, 0), visible: false, under: None })
    }

    pub fn has_picture(&self) -> bool {
        self.has_picture
    }

    pub fn changed_us(&self) -> u64 {
        self.changed_us
    }

    /// The screen's new picture since the last call: when it was shown, and how many there were.
    pub fn new_picture(&mut self) -> Option<(u64, u32)> {
        self.fresh.take()
    }

    /// Waits up to `ms` for the screen or the pointer to change.
    pub fn next(&mut self, ms: u32) -> Result<Got> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut picture = None;
        match unsafe { self.dup.AcquireNextFrame(ms, &mut info, &mut picture) } {
            Ok(()) => {}
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(Got::Nothing),
            Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => return Ok(Got::Lost),
            Err(e) => return Err(e).context("capture"),
        }
        let took = self.take(&info, picture);
        let released = unsafe { self.dup.ReleaseFrame() };
        let change = took?;
        match released {
            Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => return Ok(Got::Lost),
            r => r.context("capture")?,
        }
        Ok(if change { Got::Change } else { Got::Nothing })
    }

    fn take(&mut self, info: &DXGI_OUTDUPL_FRAME_INFO, picture: Option<IDXGIResource>) -> Result<bool> {
        let mut change = false;
        if let (true, Some(p)) = (info.LastPresentTime != 0 || !self.has_picture, picture) {
            unsafe { self.gpu.ctx.CopyResource(&self.clean, &p.cast::<ID3D11Texture2D>()?) };
            self.has_picture = true;
            change = true;
            let (now, shown) = (now_us(), counter_us(info.LastPresentTime));
            // a picture shown long ago (the first one) counts from now
            let at = if info.LastPresentTime > 0 && shown <= now && now - shown < 1_000_000 { shown } else { now };
            self.fresh = Some((at, info.AccumulatedFrames.max(1)));
        }
        if info.LastMouseUpdateTime != 0 {
            let p = info.PointerPosition;
            let (at, visible) = ((p.Position.x, p.Position.y), p.Visible.as_bool());
            change |= visible != self.visible || (visible && at != self.at);
            (self.at, self.visible) = (at, visible);
        }
        if info.PointerShapeBufferSize > 0 {
            let mut data = vec![0u8; info.PointerShapeBufferSize as usize];
            let (mut n, mut s) = (0, DXGI_OUTDUPL_POINTER_SHAPE_INFO::default());
            unsafe { self.dup.GetFramePointerShape(data.len() as u32, data.as_mut_ptr().cast(), &mut n, &mut s) }.context("the pointer's shape")?;
            let kind = match DXGI_OUTDUPL_POINTER_SHAPE_TYPE(s.Type as i32) {
                DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME => Kind::Mono,
                DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR => Kind::Masked,
                _ => Kind::Color,
            };
            let height = if kind == Kind::Mono { s.Height / 2 } else { s.Height };
            self.pointer = Some(Shape { kind, width: s.Width as usize, height: height as usize, pitch: s.Pitch as usize, data });
            change |= self.visible;
        }
        if change {
            let t = info.LastPresentTime.max(info.LastMouseUpdateTime);
            let now = now_us();
            // a picture shown long ago (the first one) counts from now
            self.changed_us = Some(counter_us(t)).filter(|&c| t > 0 && c <= now && now - c < 1_000_000).unwrap_or(now);
        }
        Ok(change)
    }

    /// The screen as it is now, with the pointer.
    pub fn compose(&mut self) -> Result<&ID3D11Texture2D> {
        let ctx = &self.gpu.ctx;
        unsafe { ctx.CopyResource(&self.shown, &self.clean) };
        let Some(shape) = self.pointer.as_ref().filter(|_| self.visible) else { return Ok(&self.shown) };
        let (x, y) = self.at;
        let Some((l, t, r, b)) = cursor::on_screen(shape, x, y, self.size.0, self.size.1) else { return Ok(&self.shown) };
        let (cl, ct, cr, cb) = self.turn.captured((l, t, r, b), self.size);
        let (w, h) = (cr - cl, cb - ct);
        if self.under.as_ref().is_none_or(|(_, s)| s.0 < w || s.1 < h) {
            let s = (w.next_power_of_two().max(64), h.next_power_of_two().max(64));
            self.under = Some((self.gpu.texture(s, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_USAGE_STAGING, D3D11_BIND_FLAG(0), D3D11_CPU_ACCESS_READ)?, s));
        }
        let Some((under, _)) = &self.under else { return Ok(&self.shown) };
        let line = w as usize * 4;
        let mut px = vec![0u8; line * h as usize];
        let part = D3D11_BOX { left: cl, top: ct, front: 0, right: cr, bottom: cb, back: 1 };
        unsafe {
            ctx.CopySubresourceRegion(under, 0, 0, 0, 0, &self.clean, 0, Some(&part));
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(under, 0, D3D11_MAP_READ, 0, Some(&mut m)).context("reading under the pointer")?;
            for (row, to) in px.chunks_exact_mut(line).enumerate() {
                let from = m.pData.cast::<u8>().add(row * m.RowPitch as usize);
                to.copy_from_slice(std::slice::from_raw_parts(from, line));
            }
            ctx.Unmap(under, 0);
        }
        cursor::draw(shape, &mut px, w as usize, (l as i32 - x) as usize, (t as i32 - y) as usize, self.turn);
        unsafe { ctx.UpdateSubresource(&self.shown, 0, Some(&part), px.as_ptr().cast(), line as u32, 0) };
        Ok(&self.shown)
    }

    pub fn shown(&self) -> &ID3D11Texture2D {
        &self.shown
    }
}

#[cfg(test)]
impl Screen {
    /// The number a test window wrote at (x, y): 16 blocks of 16 pixels, white for 1.
    pub fn read_tag(&self, x: u32, y: u32) -> Option<u32> {
        let t = self.gpu.texture((256, 1), DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_USAGE_STAGING, D3D11_BIND_FLAG(0), D3D11_CPU_ACCESS_READ).ok()?;
        let part = D3D11_BOX { left: x, top: y + 8, front: 0, right: x + 256, bottom: y + 9, back: 1 };
        unsafe {
            self.gpu.ctx.CopySubresourceRegion(&t, 0, 0, 0, 0, &self.clean, 0, Some(&part));
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.gpu.ctx.Map(&t, 0, D3D11_MAP_READ, 0, Some(&mut m)).ok()?;
            let n = (0..16).fold(0, |n, i| n | ((*m.pData.cast::<u8>().add((i * 16 + 8) * 4) > 128) as u32) << i);
            self.gpu.ctx.Unmap(&t, 0);
            Some(n)
        }
    }
}

/// Where a screen of size `from` goes in a picture of size `to`: whole, centred, on even pixels.
fn fitted(from: (u32, u32), to: (u32, u32)) -> RECT {
    let k = (to.0 as f64 / from.0 as f64).min(to.1 as f64 / from.1 as f64);
    let side = |f: u32, t: u32| {
        let len = ((f as f64 * k / 2.0).round() as u32 * 2).min(t);
        let start = (t - len) / 4 * 2;
        (start as i32, (start + len) as i32)
    };
    let ((left, right), (top, bottom)) = (side(from.0, to.0), side(from.1, to.1));
    RECT { left, top, right, bottom }
}

/// Pictures the encoder may still be reading while the next ones are made.
const POOL: usize = 6;

pub struct Converter {
    ctx: ID3D11DeviceContext,
    video: ID3D11VideoContext1,
    processor: ID3D11VideoProcessor,
    input: ID3D11VideoProcessorInputView,
    pool: Vec<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)>,
    next: usize,
}

impl Converter {
    pub fn new(gpu: &Gpu, screen: &Screen, size: (u32, u32), fps: u32) -> Result<Converter> {
        Self::of(gpu, screen.shown(), screen.size, screen.turn, size, fps)
    }

    /// From the panel's picture `shown` of a screen that is `from` on the desktop.
    fn of(gpu: &Gpu, shown: &ID3D11Texture2D, from: (u32, u32), turn: Turn, size: (u32, u32), fps: u32) -> Result<Converter> {
        let device: ID3D11VideoDevice = gpu.device.cast().context("no video processing on this graphics card")?;
        let video: ID3D11VideoContext1 = gpu.ctx.cast()?;
        let rate = DXGI_RATIONAL { Numerator: fps, Denominator: 1 };
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: turn.size(from).0,
            InputHeight: turn.size(from).1,
            OutputFrameRate: rate,
            OutputWidth: size.0,
            OutputHeight: size.1,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_QUALITY,
        };
        unsafe {
            let kinds = device.CreateVideoProcessorEnumerator(&desc).context("video processor")?;
            let processor = device.CreateVideoProcessor(&kinds, 0).context("video processor")?;
            let mut input = None;
            let view = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC { FourCC: 0, ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D, ..Default::default() };
            device.CreateVideoProcessorInputView(shown, &kinds, &view, Some(&mut input)).context("the screen as video input")?;
            let mut pool = Vec::new();
            for _ in 0..POOL {
                let t = gpu.texture(size, DXGI_FORMAT_NV12, D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_FLAG(0))?;
                let to = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC { ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D, ..Default::default() };
                let mut view = None;
                device.CreateVideoProcessorOutputView(&t, &kinds, &to, Some(&mut view)).context("an NV12 picture")?;
                pool.push((t, view.context("no output view")?));
            }
            let whole = RECT { left: 0, top: 0, right: size.0 as i32, bottom: size.1 as i32 };
            let place = fitted(from, size);
            video.VideoProcessorSetStreamFrameFormat(&processor, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            video.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false); // no "enhancing" by the driver
            if turn != Turn::No {
                let mut can = D3D11_VIDEO_PROCESSOR_CAPS::default();
                kinds.GetVideoProcessorCaps(&mut can)?;
                if can.FeatureCaps & D3D11_VIDEO_PROCESSOR_FEATURE_CAPS_ROTATION.0 as u32 == 0 {
                    bail!("this graphics card does not turn pictures: a turned screen cannot be shown");
                }
                let by = match turn {
                    Turn::Right => D3D11_VIDEO_PROCESSOR_ROTATION_90,
                    Turn::Half => D3D11_VIDEO_PROCESSOR_ROTATION_180,
                    _ => D3D11_VIDEO_PROCESSOR_ROTATION_270,
                };
                video.VideoProcessorSetStreamRotation(&processor, 0, true, by);
            }
            video.VideoProcessorSetStreamDestRect(&processor, 0, true, Some(&place));
            video.VideoProcessorSetOutputTargetRect(&processor, true, Some(&whole));
            video.VideoProcessorSetStreamColorSpace1(&processor, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            video.VideoProcessorSetOutputColorSpace1(&processor, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
            Ok(Converter { ctx: gpu.ctx.clone(), video, processor, input: input.context("no input view")?, pool, next: 0 })
        }
    }

    /// The composed screen (Screen::compose) as the next NV12 picture.
    pub fn convert(&mut self) -> Result<ID3D11Texture2D> {
        let (texture, view) = &self.pool[self.next];
        self.next = (self.next + 1) % self.pool.len();
        let mut stream = D3D11_VIDEO_PROCESSOR_STREAM { Enable: true.into(), pInputSurface: ManuallyDrop::new(Some(self.input.clone())), ..Default::default() };
        let done = unsafe { self.video.VideoProcessorBlt(&self.processor, view, 0, std::slice::from_ref(&stream)) };
        unsafe { ManuallyDrop::drop(&mut stream.pInputSurface) };
        done.context("scaling the picture")?;
        // to the graphics card now, not when Direct3D has gathered enough: the encoder waits for this picture
        unsafe { self.ctx.Flush() };
        Ok(texture.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The graphics card turns a picture the way Windows does, without turning the real screen:
    ///   cargo test a_turned_screen_comes_out_upright -- --ignored --nocapture
    #[test]
    #[ignore = "needs a real graphics card"]
    fn a_turned_screen_comes_out_upright() {
        let o = output(None).unwrap();
        let gpu = Gpu::on(&o).unwrap();
        // the desktop is 320 × 480: its quarters black, dark, light, white
        let (desk, grey) = ((320u32, 480u32), [0u8, 80, 160, 255]);
        for turn in [Turn::No, Turn::Right, Turn::Half, Turn::Left] {
            let (w, h) = turn.size(desk);
            let shown = gpu.texture((w, h), DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_FLAG(0)).unwrap();
            let mut px = vec![0u8; (w * h * 4) as usize];
            for (i, g) in grey.iter().enumerate() {
                let (x, y) = (i as u32 % 2 * 160, i as u32 / 2 * 240);
                let (l, t, r, b) = turn.captured((x, y, x + 160, y + 240), desk);
                for row in t..b {
                    px[((row * w + l) * 4) as usize..((row * w + r) * 4) as usize].fill(*g);
                }
            }
            unsafe { gpu.ctx.UpdateSubresource(&shown, 0, None, px.as_ptr().cast(), w * 4, 0) };
            let nv12 = Converter::of(&gpu, &shown, desk, turn, desk, 60).unwrap().convert().unwrap();
            let copy = gpu.texture(desk, DXGI_FORMAT_NV12, D3D11_USAGE_STAGING, D3D11_BIND_FLAG(0), D3D11_CPU_ACCESS_READ).unwrap();
            let got: Vec<u8> = unsafe {
                gpu.ctx.CopyResource(&copy, &nv12);
                let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                gpu.ctx.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut m)).unwrap();
                let at = |x: usize, y: usize| *m.pData.cast::<u8>().add(y * m.RowPitch as usize + x);
                let v = vec![at(80, 120), at(240, 120), at(80, 360), at(240, 360)];
                gpu.ctx.Unmap(&copy, 0);
                v
            };
            println!("{turn:?}: {got:?}");
            for (g, y) in grey.iter().zip(&got) {
                assert!((16 + *g as i32 * 219 / 255 - *y as i32).abs() <= 3, "{turn:?}: {got:?}");
            }
        }
    }

    #[test]
    fn a_screen_is_fitted_whole_and_centred() {
        assert_eq!(fitted((1920, 1200), (1664, 1040)), RECT { left: 0, top: 0, right: 1664, bottom: 1040 });
        assert_eq!(fitted((1600, 1000), (1600, 1200)), RECT { left: 0, top: 100, right: 1600, bottom: 1100 });
        assert_eq!(fitted((1000, 1000), (1200, 1000)), RECT { left: 100, top: 0, right: 1100, bottom: 1000 });
    }
}
