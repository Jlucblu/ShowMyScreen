//! The computer's own screen as NV12 pictures of the stream's size: Desktop Duplication, the mouse pointer drawn in
//! (windows_cursor.rs), scaled and converted by the graphics card's video processor.
use super::windows_cursor::{self as cursor, Kind, Shape};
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
    rotated: bool,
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
                rotated: !matches!(d.Rotation, DXGI_MODE_ROTATION_IDENTITY | DXGI_MODE_ROTATION_UNSPECIFIED),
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
    pub size: (u32, u32),
    /// the screen without the pointer; pointer moves need it again
    clean: ID3D11Texture2D,
    /// with the pointer: what goes out
    shown: ID3D11Texture2D,
    has_picture: bool,
    pointer: Option<Shape>,
    at: (i32, i32),
    visible: bool,
    /// for reading back what is under the pointer
    under: Option<(ID3D11Texture2D, (u32, u32))>,
}

impl Screen {
    pub fn open(gpu: &Gpu, o: &Output) -> Result<Screen> {
        if o.rotated {
            bail!("{} is turned (portrait): not supported yet", o.name);
        }
        let dup = unsafe { o.output.DuplicateOutput(&gpu.device) }.context("Desktop Duplication")?;
        let mode = unsafe { dup.GetDesc() }.ModeDesc;
        let size = (mode.Width, mode.Height);
        let picture = || gpu.texture(size, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_FLAG(0));
        Ok(Screen { gpu: gpu.clone(), dup, size, clean: picture()?, shown: picture()?, has_picture: false, pointer: None, at: (0, 0), visible: false, under: None })
    }

    pub fn has_picture(&self) -> bool {
        self.has_picture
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
        Ok(change)
    }

    /// The screen as it is now, with the pointer.
    pub fn compose(&mut self) -> Result<&ID3D11Texture2D> {
        let ctx = &self.gpu.ctx;
        unsafe { ctx.CopyResource(&self.shown, &self.clean) };
        let Some(shape) = self.pointer.as_ref().filter(|_| self.visible) else { return Ok(&self.shown) };
        let (x, y) = self.at;
        let Some((l, t, r, b)) = cursor::on_screen(shape, x, y, self.size.0, self.size.1) else { return Ok(&self.shown) };
        let (w, h) = (r - l, b - t);
        if self.under.as_ref().is_none_or(|(_, s)| s.0 < w || s.1 < h) {
            let s = (w.next_power_of_two().max(64), h.next_power_of_two().max(64));
            self.under = Some((self.gpu.texture(s, DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_USAGE_STAGING, D3D11_BIND_FLAG(0), D3D11_CPU_ACCESS_READ)?, s));
        }
        let Some((under, _)) = &self.under else { return Ok(&self.shown) };
        let line = w as usize * 4;
        let mut px = vec![0u8; line * h as usize];
        let part = D3D11_BOX { left: l, top: t, front: 0, right: r, bottom: b, back: 1 };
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
        cursor::draw(shape, &mut px, w as usize, (l as i32 - x) as usize, (t as i32 - y) as usize);
        unsafe { ctx.UpdateSubresource(&self.shown, 0, Some(&part), px.as_ptr().cast(), line as u32, 0) };
        Ok(&self.shown)
    }

    pub fn shown(&self) -> &ID3D11Texture2D {
        &self.shown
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
    video: ID3D11VideoContext1,
    processor: ID3D11VideoProcessor,
    input: ID3D11VideoProcessorInputView,
    pool: Vec<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)>,
    next: usize,
}

impl Converter {
    pub fn new(gpu: &Gpu, screen: &Screen, size: (u32, u32), fps: u32) -> Result<Converter> {
        let device: ID3D11VideoDevice = gpu.device.cast().context("no video processing on this graphics card")?;
        let video: ID3D11VideoContext1 = gpu.ctx.cast()?;
        let rate = DXGI_RATIONAL { Numerator: fps, Denominator: 1 };
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: screen.size.0,
            InputHeight: screen.size.1,
            OutputFrameRate: rate,
            OutputWidth: size.0,
            OutputHeight: size.1,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_QUALITY,
        };
        unsafe {
            let kinds = device.CreateVideoProcessorEnumerator(&desc).context("video processor")?;
            let processor = device.CreateVideoProcessor(&kinds, 0).context("video processor")?;
            let mut input = None;
            let from = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC { FourCC: 0, ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D, ..Default::default() };
            device.CreateVideoProcessorInputView(screen.shown(), &kinds, &from, Some(&mut input)).context("the screen as video input")?;
            let mut pool = Vec::new();
            for _ in 0..POOL {
                let t = gpu.texture(size, DXGI_FORMAT_NV12, D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_FLAG(0))?;
                let to = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC { ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D, ..Default::default() };
                let mut view = None;
                device.CreateVideoProcessorOutputView(&t, &kinds, &to, Some(&mut view)).context("an NV12 picture")?;
                pool.push((t, view.context("no output view")?));
            }
            let whole = RECT { left: 0, top: 0, right: size.0 as i32, bottom: size.1 as i32 };
            let place = fitted(screen.size, size);
            video.VideoProcessorSetStreamFrameFormat(&processor, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            video.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false); // no "enhancing" by the driver
            video.VideoProcessorSetStreamDestRect(&processor, 0, true, Some(&place));
            video.VideoProcessorSetOutputTargetRect(&processor, true, Some(&whole));
            video.VideoProcessorSetStreamColorSpace1(&processor, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            video.VideoProcessorSetOutputColorSpace1(&processor, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
            Ok(Converter { video, processor, input: input.context("no input view")?, pool, next: 0 })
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
        Ok(texture.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_is_fitted_whole_and_centred() {
        assert_eq!(fitted((1920, 1200), (1664, 1040)), RECT { left: 0, top: 0, right: 1664, bottom: 1040 });
        assert_eq!(fitted((1600, 1000), (1600, 1200)), RECT { left: 0, top: 100, right: 1600, bottom: 1100 });
        assert_eq!(fitted((1000, 1000), (1200, 1000)), RECT { left: 100, top: 0, right: 1100, bottom: 1000 });
    }
}
