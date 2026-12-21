# Backlog

Open work. What was done, with the measurements behind it: [CHANGELOG.md](CHANGELOG.md).

## Next (agreed order)

1. **Windows host** (required). A ready signed virtual display driver instead of our own; DXGI Desktop
   Duplication → Media Foundation H.264 with long-term references; SendInput; WASAPI loopback. The common
   code is ready for it: shortcuts (keys.rs: a platform only posts one key event), held buttons released
   at a session's end, float audio → 16-bit, Bonjour through mdns-sd, Windows socket error codes. Not
   built on Windows yet.
2. **Linux after the 2026-12-20 common-code changes**: build, test, a live session (keys and three-finger
   swipes, clicks and drags, a drop mid-drag, sound). Then the review's findings in the Linux adapter:
   lock order of `cur`/`applied` in Capture (deadlock on a bitrate change during a rebuild); appsrc
   `leaky-type=upstream` drops the new frame; fps not capped by the client's max_fps; `failed` not atomic
   and no bounds on cursor/frame metadata in linux_pw.c; `then_some` unref of NULL in gst.rs; no recovery
   after a VA-API/x264 error; the RemoteDesktop session left running after a create_display error;
   gsettings per keystroke and a blocking D-Bus call per pointer move; PrepareForSleep polled; mute
   restored on another device; a new monitor dropped when the scale is restored; fixed GstBuffer offsets.
3. **Test bench without the iPad**: the Mac viewer (the same client code) behind a link emulator that
   replays the delays, losses and blackouts seen in the host logs; scenarios with checks (Wi-Fi blackout,
   UDP dying mid-session, cable ↔ Wi-Fi, reconnect, pairing); a test picture instead of screen capture;
   CI on GitHub Actions.
4. **Linux capture latency**: DMA-BUF frames from PipeWire into OpenGL with the cursor drawn there
   (~3 ms less; today the frame is copied through the CPU). Laptops without NVIDIA use VA-API.

5. **A floating panel instead of the panel with the computer list** (sketch: ui-sketches/001-floating-menu, kept
   out of git). No button on the screen: a three-finger hold (today it opens the menu) unfolds a panel at one
   of five places — top left, top centre, top right, right centre (the default: least in the way on every
   computer), bottom centre — so that it covers no system bar on any computer (the menu bar on a Mac, GNOME's
   top bar, the Windows and KDE taskbars). The place is chosen in the menu. Buttons: the menu (the computer
   list), keyboard, stream mode (the speedometer with its three needle positions), statistics, disconnect
   (asks first). A tap outside folds it. Solid dark background: no blur (UIVisualEffectView is heavy on the
   A6X over a 60 fps picture). Touches on the panel never reach the mouse. Geometry (places, nearest, frame
   within 12 pt of the edges) in C with tests.
## Later

- **Client:** support iOS 9.3.x on iPad 2 and iPad 3 alongside iOS 10 and iOS 11+ in one codebase.
  Plan a universal build (armv7, armv7s, arm64), a simulator build, iPhone support and an adaptive UI
  (safe areas).
- **Protocol:** client capabilities in HELLO (screen scale, decoder limit, codecs; optional fields), and
  the host fitting the display to them (aspect ratio, size in points, stream size within the decoder's
  limit) on every platform.
- **Linux:** a dependency check at start-up (GNOME/Wayland, Mutter APIs, PipeWire, GStreamer elements,
  usbmuxd); NVENC only where OpenGL runs on the NVIDIA card; other GNOME versions and distributions
  (Ubuntu 24.04, Fedora, Debian 12); wlroots compositors (Sway, Hyprland).
- **Distribution:** TestFlight / App Store; renewing the iPad app's signature automatically; Linux packages
  (.deb, Flatpak or AppImage).
- **Android client** (MediaCodec, AudioTrack, NSD, Monocypher, UDP with FEC/NACK; Wi-Fi first).

## To discuss

- **X11 desktops:** through the `evdi` kernel module (DisplayLink) or through a free connector found in
  `/sys/class/drm` with XShm/XDamage/XTest (Intel/AMD; NVIDIA separately)?
- **What first:** the Windows host or X11?
- **KDE Plasma:** the portal back end (xdg-desktop-portal ScreenCast + RemoteDesktop, one path for KDE and
  GNOME) or KWin's own `zkde_screencast`?
- **Latency and smoothness** (to measure first, one change at a time): the A6X decoder's steady limit per
  stream size, cold and after 10 minutes (criterion proposed: P-frame p95 ≤ 80 % of the frame time, no
  growing backlog); capture asking for 1/120 with our own 60 fps pacing (the logs peak at 58 fps);
  a shorter rate window so keyframes are smaller (they take 30–35 ms to decode); one sharp frame after
  ~180 ms of stillness; stream size and fps adapting to the decoder, the user's choice first (a decoder
  falling behind shows as frames waiting on the iPad with a clean network; the network as a rising RTT,
  losses and NACKs; FRAME_SHOWN is only the hand-over to the layer, so a new signal is needed, e.g.
  readyForMoreMediaData; down after 3 s of overload, up after 60 s of calm, at most once a minute).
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
- Full-screen changes can spike latency to 50–60 ms even over USB (large frames).
- The iOS 10 keyboard covers about half the screen; the split keyboard (hold the hide key) is smaller.
- `CGVirtualDisplay` is a private macOS API and may break with a future macOS.
