//! The second display on Windows: the monitor of the Virtual Display Driver (VirtualDrivers, MIT, signed), installed
//! once with administrator rights (`--install-display-driver`). The driver always has its monitor; this puts it on
//! the desktop for a session and takes it off again, which needs no rights. (The driver's own way, commands through a
//! pipe, cannot bring the number of monitors to zero.)

/// The sizes the driver offers, read by it only as it starts; the first is the one it prefers: every iPad's own
/// screen and half of it, then usual ones for --display.
pub const MODES: [(u32, u32); 21] = [
    (2048, 1536), (1024, 768), (2160, 1620), (1080, 810), (2224, 1668), (1112, 834), (2360, 1640), (1180, 820),
    (2388, 1668), (1194, 834), (2420, 1668), (1210, 834), (2732, 2048), (1366, 1024), (2752, 2064), (1376, 1032),
    (2266, 1488), (1600, 1200), (1280, 960), (1920, 1080), (2560, 1600),
];

/// How often Windows shows a new picture there, the first the driver offers. The stream stays at 60 a second: twice
/// as often only means that a change waits half as long to be shown, and so to be captured.
const RATES: [u32; 2] = [120, 60];

/// The driver's own settings file with our sizes in place of its.
pub fn with_modes(xml: &str) -> Option<String> {
    let modes: String = MODES
        .iter()
        .flat_map(|(w, h)| RATES.map(|r| format!("\r\n        <resolution><width>{w}</width><height>{h}</height><refresh_rate>{r}</refresh_rate></resolution>")))
        .collect();
    let xml = replace_inside(xml, "resolutions", &format!("{modes}\r\n    "))?;
    replace_inside(&xml, "global", "") // more refresh rates for each size
}

fn replace_inside(xml: &str, tag: &str, new: &str) -> Option<String> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let from = xml.find(&open)? + open.len();
    let to = from + xml[from..].find(&close)?;
    Some(format!("{}{new}{}", &xml[..from], &xml[to..]))
}

/// The mode for a display of `want` pixels: that very one, or the nearest shape, then the nearest size.
pub fn best_mode(want: (u32, u32), modes: &[(u32, u32)]) -> Option<(u32, u32)> {
    let shape = |m: (u32, u32)| ((m.0 as f64 / m.1 as f64) / (want.0 as f64 / want.1 as f64)).ln().abs();
    let size = |m: (u32, u32)| (m.0 as f64 * m.1 as f64 / (want.0 as f64 * want.1 as f64)).ln().abs();
    // shapes within 1 % are the same
    let key = |m: (u32, u32)| ((shape(m) * 100.0) as u32, size(m));
    modes.iter().copied().filter(|m| m.0 > 0 && m.1 > 0).min_by(|&a, &b| {
        let (a, b) = (key(a), key(b));
        a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
    })
}

/// x, y, width, height on the desktop; the main screen is at 0, 0.
pub type Rect = (i32, i32, i32, i32);

/// Where the display goes: where it was last, if it still fits beside the other screens, else to the right of them.
pub fn place(saved: Option<(i32, i32)>, (w, h): (u32, u32), others: &[Rect]) -> (i32, i32) {
    let (w, h) = (w as i32, h as i32);
    let fits = |&(x, y): &(i32, i32)| {
        let shared = |a: i32, al: i32, b: i32, bl: i32| (a + al).min(b + bl) - a.max(b); // 0: they touch
        let sides = |o: &Rect| (shared(x, w, o.0, o.2), shared(y, h, o.1, o.3));
        others.iter().all(|o| matches!(sides(o), (a, b) if a <= 0 || b <= 0))
            && others.iter().any(|o| matches!(sides(o), (0, b) if b > 0) || matches!(sides(o), (a, 0) if a > 0))
    };
    saved.filter(fits).unwrap_or_else(|| others.iter().max_by_key(|o| o.0 + o.2).map_or((0, 0), |o| (o.0 + o.2, o.1)))
}

/// The scales Windows offers, in per cent; it counts them from the one it recommends for a screen.
const SCALES: [u32; 12] = [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500];

/// The step for a scale, of a screen whose steps go from `min` (100 %) to `max`.
pub fn scale_step(percent: u32, min: i32, max: i32) -> i32 {
    let i = SCALES.iter().position(|&s| s >= percent).unwrap_or(SCALES.len() - 1) as i32;
    (i + min).clamp(min, max.max(min))
}

pub fn scale_percent(step: i32, min: i32) -> Option<u32> {
    SCALES.get(usize::try_from(step - min).ok()?).copied()
}

/// Where the display was and its scale, kept between sessions ("x y percent").
pub fn parse_kept(s: &str) -> Option<((i32, i32), u32)> {
    let mut p = s.split_whitespace();
    Some(((p.next()?.parse().ok()?, p.next()?.parse().ok()?), p.next()?.parse().ok()?))
}

#[cfg(windows)]
pub use system::*;

#[cfg(windows)]
mod system {
    use super::*;
    use crate::platform::windows_capture::wide;
    use ::windows::core::{w, HSTRING, PCWSTR};
    use ::windows::Win32::Devices::DeviceAndDriverInstallation::*;
    use ::windows::Win32::Devices::Display::*;
    use ::windows::Win32::Foundation::{ERROR_SUCCESS, HWND, LUID, POINTL};
    use ::windows::Win32::Graphics::Gdi::*;
    use ::windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
    use ::windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    use ::windows::Win32::UI::Shell::IsUserAnAdmin;
    use anyhow::{bail, Context, Result};
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    const HARDWARE_ID: &str = "Root\\MttVDD";
    const URL: &str = "https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/download/26.12.3/VirtualDisplayDriver-x64.Driver.Only.zip";
    const SHA256: &str = "9238068c6288e05445381e7bfb111d71e1a554d44f5f9293d5156d181c83c066";

    /// The display this process put on the desktop.
    static OURS: Mutex<Option<String>> = Mutex::new(None);

    fn ours() -> std::sync::MutexGuard<'static, Option<String>> {
        OURS.lock().unwrap_or_else(|e| e.into_inner())
    }

    struct Device {
        name: String,
        attached: bool,
        monitor: bool,
        ours: bool,
    }

    fn devices() -> Vec<Device> {
        let mut out = Vec::new();
        for i in 0.. {
            let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            if !unsafe { EnumDisplayDevicesW(None, i, &mut d, 0) }.as_bool() {
                break;
            }
            let name = wide(&d.DeviceName);
            let mut m = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            let monitor = unsafe { EnumDisplayDevicesW(&HSTRING::from(&name), 0, &mut m, 0) }.as_bool();
            out.push(Device {
                attached: d.StateFlags.contains(DISPLAY_DEVICE_ATTACHED_TO_DESKTOP),
                monitor,
                ours: wide(&d.DeviceID).eq_ignore_ascii_case(HARDWARE_ID) || wide(&d.DeviceString) == "Virtual Display Driver",
                name,
            });
        }
        out
    }

    /// The driver's display (\\.\DISPLAY5), on the desktop or not; None: no driver.
    pub fn find() -> Option<String> {
        devices().into_iter().filter(|d| d.ours).max_by_key(|d| (d.attached, d.monitor)).map(|d| d.name)
    }

    /// Whether `name` is the driver's.
    pub fn is_virtual(name: &str) -> bool {
        devices().iter().any(|d| d.ours && d.name == name)
    }

    fn mode_of(name: &str, which: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
        let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        unsafe { EnumDisplaySettingsExW(&HSTRING::from(name), which, &mut m, ENUM_DISPLAY_SETTINGS_FLAGS(0)) }.as_bool().then_some(m)
    }

    fn rect(m: &DEVMODEW) -> Rect {
        let p = unsafe { m.Anonymous1.Anonymous2.dmPosition };
        (p.x, p.y, m.dmPelsWidth as i32, m.dmPelsHeight as i32)
    }

    /// Asks for a size and a place (0×0: off the desktop) and applies it.
    fn set_mode(name: &str, (w, h): (u32, u32), (x, y): (i32, i32)) -> Result<()> {
        let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, dmPelsWidth: w, dmPelsHeight: h, ..Default::default() };
        m.dmFields = DM_POSITION | DM_PELSWIDTH | DM_PELSHEIGHT;
        m.Anonymous1.Anonymous2.dmPosition = POINTL { x, y };
        if w > 0 {
            m.dmFields |= DM_DISPLAYFREQUENCY;
        }
        let mut asked = DISP_CHANGE_SUCCESSFUL;
        for rate in RATES {
            m.dmDisplayFrequency = rate; // not looked at when it goes off the desktop
            asked = unsafe { ChangeDisplaySettingsExW(&HSTRING::from(name), Some(&m), None, CDS_UPDATEREGISTRY | CDS_NORESET, None) };
            if asked == DISP_CHANGE_SUCCESSFUL {
                break; // a driver installed before 2026-12-26 offers 60 only
            }
        }
        if asked != DISP_CHANGE_SUCCESSFUL {
            bail!("Windows refused {w}x{h} for {name} ({})", asked.0);
        }
        let done = unsafe { ChangeDisplaySettingsExW(PCWSTR::null(), None, None, CDS_TYPE(0), None) };
        if done != DISP_CHANGE_SUCCESSFUL {
            bail!("Windows did not apply {w}x{h} to {name} ({})", done.0);
        }
        Ok(())
    }

    fn wait_attached(name: &str, on: bool) -> bool {
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            if devices().iter().any(|d| d.name == name && d.attached == on) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    fn kept_path() -> PathBuf {
        crate::secure::config_dir().join("second-display")
    }

    /// Puts the driver's display on the desktop with `want` pixels. Returns its name and what it got.
    pub fn attach(want: (u32, u32), hidpi: bool) -> Result<(String, String)> {
        let name = find().context("the display driver is not installed: run `ipd-host --install-display-driver` once, as administrator")?;
        let mut ours = ours();
        let modes: Vec<_> = (0..).map_while(|i| mode_of(&name, ENUM_DISPLAY_SETTINGS_MODE(i))).map(|m| (m.dmPelsWidth, m.dmPelsHeight)).collect();
        // off the desktop it may list none: ask for ours then
        let size = best_mode(want, if modes.is_empty() { &MODES } else { &modes }).unwrap_or(want);
        let others: Vec<Rect> = devices().iter().filter(|d| d.attached && d.name != name).filter_map(|d| mode_of(&d.name, ENUM_CURRENT_SETTINGS)).map(|m| rect(&m)).collect();
        let kept = std::fs::read_to_string(kept_path()).ok().and_then(|s| parse_kept(&s));
        let at = place(kept.map(|k| k.0), size, &others);
        let first = set_mode(&name, size, at);
        if first.is_err() || !wait_attached(&name, true) {
            // the older call does not bring back every screen: extend the desktop as Win+P does, then set the size
            eprintln!("second display: {}; extending the desktop instead", first.err().map_or("not on the desktop".into(), |e| format!("{e:#}")));
            let r = unsafe { SetDisplayConfig(None, None, SDC_APPLY | SDC_TOPOLOGY_EXTEND) };
            if r != 0 || !wait_attached(&name, true) {
                bail!("the second display does not come onto the desktop ({r})");
            }
            set_mode(&name, size, at)?;
        }
        *ours = Some(name.clone());
        let percent = kept.map_or(if hidpi { 200 } else { 100 }, |k| k.1);
        set_scale(&name, percent);
        let (x, y, w, h) = mode_of(&name, ENUM_CURRENT_SETTINGS).map_or((at.0, at.1, size.0 as i32, size.1 as i32), |m| rect(&m));
        let rate = mode_of(&name, ENUM_CURRENT_SETTINGS).map_or(0, |m| m.dmDisplayFrequency);
        let got = format!("{name} {w}x{h} {rate} Hz at {x},{y}, scale {}", scale_of(&name).map_or("unknown".into(), |p| format!("{p} %")));
        Ok((name, got))
    }

    /// Takes the display this process put on the desktop off it again; its place and scale are kept for the next
    /// time (the user may have changed them in Windows' settings).
    pub fn detach() {
        let mut ours = ours();
        let Some(name) = ours.take() else { return };
        let Some(m) = mode_of(&name, ENUM_CURRENT_SETTINGS).filter(|m| m.dmPelsWidth > 0) else { return };
        let (x, y, ..) = rect(&m);
        if let Some(p) = scale_of(&name) {
            let path = kept_path();
            let _ = path.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(path, format!("{x} {y} {p}\n"));
        }
        take_off(&name);
    }

    fn take_off(name: &str) {
        match set_mode(name, (0, 0), (0, 0)) {
            Ok(()) if wait_attached(name, false) => eprintln!("second display off the desktop"),
            Ok(()) => eprintln!("second display: still on the desktop"),
            Err(e) => eprintln!("second display: {e:#}"),
        }
    }

    /// Windows puts a new monitor on the desktop by itself, and a host that was killed leaves its display there:
    /// off with it, unless it is the only screen.
    pub fn tidy() {
        let all = devices();
        if all.iter().any(|d| d.attached && !d.ours) {
            for d in all.iter().filter(|d| d.attached && d.ours) {
                take_off(&d.name);
            }
        }
    }

    /// One of the computer's own screens.
    pub struct Own {
        /// \\.\DISPLAY1; it may change with the layout
        pub device: String,
        /// the monitor and its port, the same after a restart
        pub key: String,
        /// as Windows' settings call it; empty: a built-in panel that has no name
        pub label: String,
        pub main: bool,
    }

    /// The screens on the desktop without the driver's; of screens that show the same only the first.
    pub fn own_screens() -> Vec<Own> {
        let mut out: Vec<Own> = Vec::new();
        for p in active_paths() {
            let Some(device) = source_name(p.sourceInfo.adapterId, p.sourceInfo.id) else { continue };
            if out.iter().any(|o| o.device == device) || is_virtual(&device) {
                continue;
            }
            let mut t = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            t.header = header(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME.0, size_of_val(&t), p.targetInfo.adapterId, p.targetInfo.id);
            let (key, label) = match unsafe { DisplayConfigGetDeviceInfo(&mut t.header) } {
                0 => (wide(&t.monitorDevicePath), wide(&t.monitorFriendlyDeviceName)),
                _ => Default::default(),
            };
            let main = mode_of(&device, ENUM_CURRENT_SETTINGS).is_some_and(|m| matches!(rect(&m), (0, 0, ..)));
            out.push(Own { key: if key.is_empty() { device.clone() } else { key }, device, label, main });
        }
        out
    }

    // ---------- the scale: what Windows' own settings use; not documented, known since Windows 10 ----------

    #[repr(C)]
    struct Scale {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
        min: i32,
        now: i32,
        max: i32,
    }

    #[repr(C)]
    struct NewScale {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
        step: i32,
    }

    fn active_paths() -> Vec<DISPLAYCONFIG_PATH_INFO> {
        let (mut np, mut nm) = (0, 0);
        if unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) } != ERROR_SUCCESS {
            return Vec::new();
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        if unsafe { QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None) } != ERROR_SUCCESS {
            return Vec::new();
        }
        paths.truncate(np as usize);
        paths
    }

    fn source_name(adapter: LUID, id: u32) -> Option<String> {
        let mut s = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
        s.header = header(DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME.0, size_of_val(&s), adapter, id);
        (unsafe { DisplayConfigGetDeviceInfo(&mut s.header) } == 0).then(|| wide(&s.viewGdiDeviceName))
    }

    /// The display as the display configuration names it.
    fn source_of(name: &str) -> Option<(LUID, u32)> {
        active_paths().iter().map(|p| (p.sourceInfo.adapterId, p.sourceInfo.id)).find(|&(adapter, id)| source_name(adapter, id).as_deref() == Some(name))
    }

    fn header(kind: i32, size: usize, adapter: LUID, id: u32) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
        DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(kind), size: size as u32, adapterId: adapter, id }
    }

    fn scale_info(name: &str) -> Option<Scale> {
        let (adapter, id) = source_of(name)?;
        let mut s = Scale { header: header(-3, size_of::<Scale>(), adapter, id), min: 0, now: 0, max: 0 };
        (unsafe { DisplayConfigGetDeviceInfo(&mut s.header) } == 0).then_some(s)
    }

    fn scale_of(name: &str) -> Option<u32> {
        scale_info(name).and_then(|s| scale_percent(s.now, s.min))
    }

    fn set_scale(name: &str, percent: u32) {
        let Some(s) = scale_info(name) else {
            eprintln!("second display: Windows does not say its scale; it can be set in Settings, Display");
            return;
        };
        let step = scale_step(percent, s.min, s.max);
        if step != s.now {
            let n = NewScale { header: header(-4, size_of::<NewScale>(), s.header.adapterId, s.header.id), step };
            let r = unsafe { DisplayConfigSetDeviceInfo(&n.header) };
            if r != 0 {
                eprintln!("second display: a scale of {percent} % refused ({r})");
            }
        }
    }

    // ---------- the driver: once, as administrator ----------

    struct Devs(HDEVINFO);

    impl Drop for Devs {
        fn drop(&mut self) {
            let _ = unsafe { SetupDiDestroyDeviceInfoList(self.0) };
        }
    }

    fn empty_device() -> SP_DEVINFO_DATA {
        SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() }
    }

    /// The driver's devices in the system (normally one).
    fn installed() -> Result<(Devs, Vec<SP_DEVINFO_DATA>)> {
        let set = Devs(unsafe { SetupDiGetClassDevsW(Some(&GUID_DEVCLASS_DISPLAY), None, None, DIGCF_PRESENT) }?);
        let mut out = Vec::new();
        for i in 0.. {
            let mut d = empty_device();
            if unsafe { SetupDiEnumDeviceInfo(set.0, i, &mut d) }.is_err() {
                break;
            }
            let mut ids = [0u8; 1024];
            if unsafe { SetupDiGetDeviceRegistryPropertyW(set.0, &d, SPDRP_HARDWAREID, None, Some(&mut ids), None) }.is_ok() {
                let ids: Vec<u16> = ids.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
                if ids.split(|&c| c == 0).any(|id| String::from_utf16_lossy(id).eq_ignore_ascii_case(HARDWARE_ID)) {
                    out.push(d);
                }
            }
        }
        Ok((set, out))
    }

    fn admin() -> Result<()> {
        if !unsafe { IsUserAnAdmin() }.as_bool() {
            bail!("this needs administrator rights: open the terminal with \"Run as administrator\" and run it again");
        }
        Ok(())
    }

    /// One of Windows' own programs (curl, tar).
    fn run(tool: &str, args: &[&std::ffi::OsStr]) -> Result<()> {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let path = Path::new(&root).join("System32").join(tool);
        let status = std::process::Command::new(&path).args(args).status().with_context(|| format!("starting {}", path.display()))?;
        if !status.success() {
            bail!("{tool} failed ({status})");
        }
        Ok(())
    }

    /// Where the driver reads its settings.
    fn settings_dir() -> PathBuf {
        let mut buf = [0u16; 260];
        let mut n = size_of_val(&buf) as u32;
        let r = unsafe {
            RegGetValueW(HKEY_LOCAL_MACHINE, w!("SOFTWARE\\MikeTheTech\\VirtualDisplayDriver"), w!("VDDPATH"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut n))
        };
        let own = wide(&buf);
        if r == ERROR_SUCCESS && !own.is_empty() { own.into() } else { "C:\\VirtualDisplayDriver".into() }
    }

    fn write_settings(package: &Path) -> Result<()> {
        let xml = std::fs::read_to_string(package.join("vdd_settings.xml")).context("the driver's settings file")?;
        let xml = with_modes(&xml).context("the driver's settings file has another form")?;
        let dir = settings_dir();
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("vdd_settings.xml");
        let before = dir.join("vdd_settings.before-showmyscreen.xml");
        if path.exists() && !before.exists() {
            std::fs::copy(&path, &before)?;
            println!("your settings of the driver are kept in {}", before.display());
        }
        std::fs::write(&path, xml).with_context(|| format!("writing {}", path.display()))
    }

    /// A device for the driver to serve: there is no hardware that would announce itself.
    fn create_device() -> Result<()> {
        unsafe {
            let set = Devs(SetupDiCreateDeviceInfoList(Some(&GUID_DEVCLASS_DISPLAY), None)?);
            let mut d = empty_device();
            SetupDiCreateDeviceInfoW(set.0, w!("Display"), &GUID_DEVCLASS_DISPLAY, w!("Virtual Display Driver"), None, DICD_GENERATE_ID, Some(&mut d))?;
            let ids: Vec<u8> = HARDWARE_ID.encode_utf16().chain([0, 0]).flat_map(u16::to_le_bytes).collect();
            SetupDiSetDeviceRegistryPropertyW(set.0, &mut d, SPDRP_HARDWAREID, Some(&ids))?;
            SetupDiCallClassInstaller(DIF_REGISTERDEVICE, set.0, Some(&d))?;
        }
        Ok(())
    }

    fn remove_devices() -> Result<(usize, bool)> {
        let (set, found) = installed()?;
        let mut reboot = false;
        for d in &found {
            let mut r = Default::default();
            unsafe { DiUninstallDevice(HWND::default(), set.0, d, 0, Some(&mut r)) }.context("removing the display driver's device")?;
            reboot |= r.as_bool();
        }
        Ok((found.len(), reboot))
    }

    pub fn install() -> Result<()> {
        admin()?;
        if !cfg!(target_arch = "x86_64") {
            bail!("only for 64-bit Intel and AMD computers so far");
        }
        let dir = std::env::temp_dir().join(format!("showmyscreen-driver-{}", std::process::id()));
        std::fs::create_dir(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let r = install_from(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        r
    }

    fn install_from(dir: &Path) -> Result<()> {
        println!("downloading the Virtual Display Driver 26.12.3 (VirtualDrivers, MIT licence)");
        let zip = dir.join("driver.zip");
        run("curl.exe", &["-fsSL".as_ref(), "--retry".as_ref(), "3".as_ref(), "-o".as_ref(), zip.as_os_str(), URL.as_ref()])?;
        let mut hash = [0u8; 32];
        unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, &std::fs::read(&zip)?, &mut hash) }.ok()?;
        let hash: String = hash.iter().map(|b| format!("{b:02x}")).collect();
        if hash != SHA256 {
            bail!("the download is not the file it should be (SHA-256 {hash}): nothing was installed");
        }
        run("tar.exe", &["-xf".as_ref(), zip.as_os_str(), "-C".as_ref(), dir.as_os_str()])?;
        write_settings(dir)?; // before the driver starts: it reads them only then
        let new = installed()?.1.is_empty();
        if new {
            create_device().context("creating the device")?;
        }
        println!("installing; Windows may ask whether to trust SignPath Foundation, who signed it");
        let mut reboot = Default::default();
        let inf = HSTRING::from(dir.join("MttVDD.inf").as_path());
        if let Err(e) = unsafe { UpdateDriverForPlugAndPlayDevicesW(None, &HSTRING::from(HARDWARE_ID), &inf, INSTALLFLAG_FORCE, Some(&mut reboot)) } {
            if new {
                let _ = remove_devices();
            }
            return Err(e).context("installing the driver");
        }
        if reboot.as_bool() {
            println!("installed; restart the computer to finish");
            return Ok(());
        }
        let end = Instant::now() + Duration::from_secs(15);
        while find().is_none() {
            if Instant::now() > end {
                bail!("the driver is installed but its display does not appear: look at Display adapters in the Device Manager");
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        std::thread::sleep(Duration::from_secs(3)); // Windows puts a new monitor on the desktop
        tidy();
        println!("installed: the second display appears when an iPad connects");
        Ok(())
    }

    pub fn remove() -> Result<()> {
        admin()?;
        let (n, reboot) = remove_devices()?;
        println!("{}{}", if n == 0 { "the display driver was not installed" } else { "display driver removed" }, if reboot { "; restart the computer to finish" } else { "" });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = "<vdd_settings><monitors><count>1</count></monitors>\n<global><g_refresh_rate>60</g_refresh_rate><g_refresh_rate>240</g_refresh_rate></global>\n<resolutions>\n<resolution><width>1920</width></resolution></resolutions><auto_resolutions><enabled>false</enabled></auto_resolutions></vdd_settings>";

    #[test]
    fn the_drivers_settings_get_our_sizes_and_keep_the_rest() {
        let x = with_modes(XML).unwrap();
        assert_eq!(x.matches("<resolution>").count(), MODES.len() * RATES.len());
        assert!(x.contains("<width>2048</width><height>1536</height><refresh_rate>60</refresh_rate>"));
        assert!(x.contains("<width>2048</width><height>1536</height><refresh_rate>120</refresh_rate>"));
        assert!(x.contains("<global></global>") && !x.contains("240") && !x.contains(">1920</width></resolution></resolutions>"));
        assert!(x.contains("<count>1</count>") && x.contains("<auto_resolutions><enabled>false</enabled></auto_resolutions>"));
        assert_eq!(with_modes(&x).as_deref(), Some(&*x), "a second time changes nothing");
        assert_eq!(with_modes("<vdd_settings/>"), None);
    }

    #[test]
    fn a_display_gets_its_own_size_or_the_nearest_of_its_shape() {
        assert_eq!(best_mode((2048, 1536), &MODES), Some((2048, 1536)));
        assert_eq!(best_mode((2000, 1500), &MODES), Some((2048, 1536)));
        assert_eq!(best_mode((3840, 2160), &MODES), Some((1920, 1080)), "the shape comes first");
        assert_eq!(best_mode((2048, 1536), &[(800, 600), (1920, 1080)]), Some((800, 600)));
        assert_eq!(best_mode((2048, 1536), &[]), None);
    }

    #[test]
    fn the_display_goes_where_it_was_if_it_still_fits() {
        let main = (0, 0, 2560, 1600);
        let size = (2048, 1536);
        assert_eq!(place(None, size, &[main]), (2560, 0), "to the right at first");
        assert_eq!(place(Some((-2048, 100)), size, &[main]), (-2048, 100), "left of it");
        assert_eq!(place(Some((300, 1600)), size, &[main]), (300, 1600), "below it");
        assert_eq!(place(Some((3000, 0)), size, &[main]), (2560, 0), "a gap: a screen is gone");
        assert_eq!(place(Some((1000, 0)), size, &[main]), (2560, 0), "over another one");
        assert_eq!(place(Some((2560, 1600)), size, &[main]), (2560, 0), "only corners touch");
        assert_eq!(place(Some((2560, 0)), size, &[main, (2560, 0, 1920, 1080)]), (4480, 0), "a new screen took the place");
        assert_eq!(place(None, size, &[]), (0, 0));
    }

    #[test]
    fn scales_count_from_the_recommended_one() {
        // recommended 150 %: 100 % is two steps below
        assert_eq!(scale_step(200, -2, 5), 2);
        assert_eq!(scale_step(100, -2, 5), -2);
        assert_eq!(scale_step(500, -2, 5), 5, "at most what the screen allows");
        assert_eq!(scale_percent(2, -2), Some(200));
        assert_eq!(scale_percent(-3, -2), None);
        for p in SCALES {
            assert_eq!(scale_percent(scale_step(p, -1, 11), -1), Some(p));
        }
    }

    #[test]
    fn the_place_is_read_back() {
        assert_eq!(parse_kept("-2048 100 200\n"), Some(((-2048, 100), 200)));
        assert_eq!(parse_kept("1 2"), None);
        assert_eq!(parse_kept("junk"), None);
    }
}
