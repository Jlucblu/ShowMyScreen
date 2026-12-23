# Backlog

Open work. What was done, with the measurements behind it: [CHANGELOG.md](CHANGELOG.md).

## Next

On the Mac, in this order (decided 2026-12-22); the Windows and Linux hosts are built on their own machines.

1. **Test bench without the iPad**, next parts (host/tests/bench.rs has nine scenarios, .github/workflows runs them): the delays and losses seen in the host logs replayed; the iPad's own client code (the Mac viewer) with a
   picture its decoder really shows.
2. **Mirroring:** the choice of a screen and the memory are done; to check on the devices with the release build
   (start in mirroring, two screens, unplugging the mirrored one). Then perhaps the list of screens on the iPad.
3. **Device capabilities:** the screen's scale and the decoder's level are in HELLO, and the host makes the
   display and the stream for them. To check on the devices with the release build (the iPad 4 as before);
   codecs when there is one besides H.264. Screens that are not 4:3 and have no exact multiple-of-16 size get
   half their pixels (fit.rs): better sizes when such a device is supported.
4. **iOS 9.3.x with iPad 2, mini and iPad 3:** built into the same app, not tried on a device (there is none).
   With one: decode-bench first (is 60 fps steady, does the iPad 3 take more than 1152×864), then the cable,
   Wi-Fi, sound, gestures, the keyboard, sleep and reconnecting.

On the other machines:

- **Windows host** (required). A ready signed virtual display driver instead of our own; DXGI Desktop
  Duplication → Media Foundation H.264 with long-term references; SendInput; WASAPI loopback. The common
  code is ready for it: shortcuts (keys.rs: a platform only posts one key event), held buttons released
  at a session's end, float audio → 16-bit, Bonjour through mdns-sd, Windows socket error codes. Not
  built on Windows yet.
- **Linux after the 2026-12-20 common-code changes**: the live session is done but for a drop mid-drag and a
  dead cable handing over to Wi-Fi. Level with the macOS host: the log and
  opening at login in the menu, pairing (see "Pairing" below);
  recovery frames instead of keyframes (the next item, 3). Then the review's
  findings in the Linux adapter: appsrc `leaky-type=upstream` drops the new frame; fps not capped by the
  client's max_fps; `failed` not atomic and no bounds on cursor/frame metadata in linux_pw.c; `then_some`
  unref of NULL in gst.rs; no recovery after a VA-API/x264 error; the RemoteDesktop session left running after
  a create_display error; gsettings per keystroke and a blocking D-Bus call per pointer move; PrepareForSleep
  polled; a new monitor dropped when the scale is restored; fixed GstBuffer offsets.
- **Linux: one path for every desktop** (GNOME, KDE, X11, then Sway / Hyprland; planned 2026-12-22). Today
  the screen, capture and input go through Mutter, so only GNOME works. Linux only: macOS and Windows keep
  their own encoders. In order:
  1. *The current version on the iPad*, as the point to compare with: done 2026-12-22.
  2. *`evdi` tried in a small program, without the host*, on GNOME with NVIDIA: does the screen appear; does
     GNOME remember its layout when we set the EDID serial (that would end the reset to 60 Hz / 133 % that
     breaks fullscreen apps); do frames and the cursor arrive, and how late. Needs `evdi-dkms` (root once;
     signed where Secure Boot is on). **Decision point:** if it fails, xdg-desktop-portal instead (GNOME and
     KDE, no root, no X11; Hyprland's has no input).
  3. *OpenH264 on the CPU with long-term references*, called directly (GStreamer exposes them on no H.264
     encoder), for recovery frames on any graphics card. Test: drop frames, the picture after the recovery
     frame is right. Then against NVENC on the iPad: sharp text, latency, load. Does not depend on 2.
     Measured 2026-12-22 (Ryzen 7 6800H, 1664×1248 at 60 fps, synthetic picture, per frame): NVENC 2.2–2.3 ms,
     x264 2.5–3.8 ms, OpenH264 2.8–5.2 ms and about 0.8 of a core; scaling from 2560×1920 on the CPU ~5 ms more.
  4. *Screen and capture through `evdi` in the host*, switched on by hand; the Mutter path stays.
  5. *Input through `uinput`*: touches, scrolling, keys. It sends key codes only: layouts and emoji need
     their own solution.
  6. *Other desktops*: KDE, X11, then Sway or Hyprland. Then decide what is the default and whether the
     Mutter code goes; NVENC and VA-API stay until the measurements of 3.
  7. *Installation*: a package with the module and the rights for `uinput`, a dependency check at start-up.
- **Pairing: a window on Linux** (planned 2026-12-23).
  - Linux: a window with the device's name, the code, Allow and Decline, as on the Mac. Today
    `linux::ask_pairing` always answers no: without `--pair` and a terminal a new iPad is refused, and with
    `--pair` it is accepted without a question. Then the host is started without `--pair`.
  - The code for an iPad that forgot the computer: secure.rs shows it once the iPad's answer takes over a second
    (done 2026-12-23), on Linux in the log only; `linux::show_pairing_code` and `hide_pairing_code` are empty and
    wait for the window. The iPad has the code typed in now. Not built on Linux yet.
- **Linux capture latency** (the Mutter path): DMA-BUF frames from PipeWire into OpenGL with the cursor drawn there
  (~3 ms less; today the frame is copied through the CPU). Laptops without NVIDIA use VA-API.

## Later

- **Portrait mode:** the iPad held upright shows an upright second display (768×1024 points, a 1248×1664 stream).
  First whether the iPad 4's decoder takes that shape at 60 fps (decode-bench on an upright sample): the same
  number of pixels, not tried. Then the client: the app turning, the panel, the keyboard, touches and gestures.
  The protocol: a turn during a session, today the screen's size comes only in HELLO. The host: a display of the
  other shape without ending the session, mind the pause between removing and making one (the WindowServer crash).
  Mirroring upright: the same picture, smaller. Linux as well.
- **Client:** iOS 11+ too: a universal build (armv7, armv7s, arm64), a simulator build, iPhone support and an
  adaptive UI (safe areas).
- **Linux:** a dependency check at start-up (GNOME/Wayland, Mutter APIs, PipeWire, GStreamer elements,
  usbmuxd); NVENC only where OpenGL runs on the NVIDIA card; other GNOME versions and distributions
  (Ubuntu 24.04, Fedora, Debian 12); wlroots compositors (Sway, Hyprland).
- **Distribution:** TestFlight / App Store; renewing the iPad app's signature automatically
  (About shows when it ends: "Signed until", from the app's profile); Linux packages
  (.deb, Flatpak or AppImage).
- **Android client** (MediaCodec, AudioTrack, NSD, Monocypher, UDP with FEC/NACK; Wi-Fi first).

## To discuss

- **X11 desktops:** through the `evdi` kernel module (DisplayLink; tried first, see the Linux plan in Next) or through a free connector found in
  `/sys/class/drm` with XShm/XDamage/XTest (Intel/AMD; NVIDIA separately)?
- **What first:** the Windows host or X11?
- **KDE Plasma** (if `evdi` does not work out, see the Linux plan in Next)**:** the portal back end (xdg-desktop-portal ScreenCast + RemoteDesktop, one path for KDE and
  GNOME) or KWin's own `zkde_screencast`?
- **Bitrate over Wi-Fi**: 8 stays the default, 14 and 20 are choices. Measured 2026-12-22 (iPad 4, 1664×1248, the
  Mac on Wi-Fi too, seconds with moving video, one run each):
  - 14 against 8 (151 and 123 s, one after the other): median latency 19.6 and 14.6 ms, p95 85 and 78 ms, 7.5
    and 6.8 frames lost a minute, the rate cut 6.4 and 4.4 times a minute, at the cap 78 and 89 % of the time;
  - 20 against 8 (168 and 118 s): 23 and 14.5 ms, p95 89 and 77 ms, 5 and 9 frames lost in all, cut 14 and 2.5
    times a minute; at the cap about half of the time, 14.6 Mbit/s really sent.
  Pauses of ~100 ms come at every step, with AirDrop off as well as on "Contacts Only"; cause unknown. Open: 20
  with the computer on Ethernet.
- **HEVC** (A9+ with iOS 11+): not for the iPad 4.
- **A Safari mode** (MJPEG over HTTP, Wi-Fi only, unencrypted — the screen is visible on the network; off by
  default, access by a one-time code): a probe on iOS 10.3.4 first, or not at all?
- **Three-finger swipes on the wrong display**: macOS switches the desktops of the display with the focus,
  not the cursor's (log 2026-12-20 02:02: one Ctrl+arrow per swipe, the right flags, the cursor on the
  iPad's display). A fix would need macOS's private call that switches a given display's space.

## Known issues

- Linux: fullscreen apps (XWayland games, Steam/Proton) can break when the iPad connects: Mutter applies
  its defaults on the virtual monitor's hotplug (60 Hz, scale 1.333) and the host restores the panel ~1.3 s
  later. Workaround: windowed mode or minimize before connecting.
- Linux: the virtual monitor's connector serial changes every session, so GNOME never remembers its
  settings; the host restores the layout itself. Window positions on it are not restored after a reconnect.
- Linux: three-finger swipes switch the workspaces of the main monitor only, GNOME's default
  (`org.gnome.mutter workspaces-only-on-primary`; `false` switches all screens together).
- Linux: full-screen terminal programs scroll by whole wheel clicks, each program its own number of lines.
- Linux: GNOME's UI font is larger than macOS's, so app chrome looks bigger on the iPad (use `--display`
  or a 10 pt interface font); a slight cursor lag on fast moves; the first large keyframe over Wi-Fi
  sometimes needs a 2–5 s UDP resync right after connecting.
- The iPad 4's Wi-Fi drops out for seconds at a time; at a weak signal (seen at −85 dBm on 5 GHz) iOS 10
  may even ask for the network password again. Sessions survive 15 s of silence and resync by themselves.
  Bluetooth headphones on the iPad share the 2.4 GHz radio: use a 5 GHz network.
- Wi-Fi → cable: a short hitch while the new session waits for a keyframe.
- The first connection over Wi-Fi after a pause takes a few seconds (display creation + capture start).
- macOS: if macOS resets the virtual display's mode, the watchdog sets it again on the main thread, which
  can block the menu for seconds (not seen in the logs since 2026-12-17). Watch for a WindowServer crash on
  a display created right after one was removed (seen 2026-12-12 and 2026-12-15; a 3 s cooldown guards it).
- macOS: after the Mac's screens slept, capture waits for the virtual display and resumes when they wake
  (to confirm on the device).
- macOS mirroring: a session that starts in mirroring first makes the virtual display and then removes
  it, so windows may jump to it for a moment; switching back to the second display makes the display
  anew and holds the stream for ~2–3 s.
- Input lock set in the middle of a momentum scroll drops the scroll's end: the next scroll on the Mac
  may start with a jerk (not seen yet).
- Full-screen changes can spike latency to 50–60 ms even over USB (large frames).
- The iOS 10 keyboard covers about half the screen; the split keyboard (hold the hide key) is smaller.
- `CGVirtualDisplay` is a private macOS API and may break with a future macOS.
