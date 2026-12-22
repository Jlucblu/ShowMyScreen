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
- **Linux after the 2026-12-20 common-code changes**: build, test, a live session (keys and three-finger
  swipes, clicks and drags, a drop mid-drag, sound). Then the review's findings in the Linux adapter:
  lock order of `cur`/`applied` in Capture (deadlock on a bitrate change during a rebuild); appsrc
  `leaky-type=upstream` drops the new frame; fps not capped by the client's max_fps; `failed` not atomic
  and no bounds on cursor/frame metadata in linux_pw.c; `then_some` unref of NULL in gst.rs; no recovery
  after a VA-API/x264 error; the RemoteDesktop session left running after a create_display error;
  gsettings per keystroke and a blocking D-Bus call per pointer move; PrepareForSleep polled; mute
  restored on another device; a new monitor dropped when the scale is restored; fixed GstBuffer offsets.
- **Linux capture latency**: DMA-BUF frames from PipeWire into OpenGL with the cursor drawn there
  (~3 ms less; today the frame is copied through the CPU). Laptops without NVIDIA use VA-API.

## Later

- **Client:** iOS 11+ too: a universal build (armv7, armv7s, arm64), a simulator build, iPhone support and an
  adaptive UI (safe areas).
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
- **Automatic stream mode** (R4 033, in progress): the stream size follows the decoder, the user's mode as
  the ceiling. Step 1, observing: the client logs when its display layer is not ready for more frames
  (readyForMoreMediaData; FRAME_SHOWN is only the hand-over). Then, if that signal shows overload: down
  after 3 s of it, up after 60 s of calm, at most once a minute; the network stays with the host's rate
  control. The speedometer shows "auto" in place of the needle. (The decoder's limits and 1/120 capture
  were measured and done: CHANGELOG 2026-12-20/21.)
  2026-12-22: that signal does not work (the layer is never "not ready", even when the decoder fails), and
  over the cable 1664×1248 at 60 fps held in tests: put off for the cable; for Wi-Fi the network is the limit.
- **Bitrate over Wi-Fi**: 8 stays the default, 14 and 20 are choices. Measured 2026-12-22 (iPad 4, 1664×1248, the
  Mac on Wi-Fi too, seconds with moving video, one run each):
  - 14 against 8 (151 and 123 s, one after the other): median latency 19.6 and 14.6 ms, p95 85 and 78 ms, 7.5
    and 6.8 frames lost a minute, the rate cut 6.4 and 4.4 times a minute, at the cap 78 and 89 % of the time;
  - 20 against 8 (168 and 118 s): 23 and 14.5 ms, p95 89 and 77 ms, 5 and 9 frames lost in all, cut 14 and 2.5
    times a minute; at the cap about half of the time, 14.6 Mbit/s really sent.
  Pauses of ~100 ms come at every step, with AirDrop off as well as on "Contacts Only"; cause unknown. Open: 20
  with the computer on Ethernet.
- **A step above 40 Mbit/s over the cable** (low priority): first `decode-bench` on the iPad at 40, 50 and 60 Mbit/s,
  1664×1248 and 1408×1056; only if a frame stays well within 16.7 ms.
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
- macOS mirroring: a session that starts in mirroring first makes the virtual display and then removes
  it, so windows may jump to it for a moment; switching back to the second display makes the display
  anew and holds the stream for ~2–3 s.
- Input lock set in the middle of a momentum scroll drops the scroll's end: the next scroll on the Mac
  may start with a jerk (not seen yet).
- Full-screen changes can spike latency to 50–60 ms even over USB (large frames).
- The iOS 10 keyboard covers about half the screen; the split keyboard (hold the hide key) is smaller.
- `CGVirtualDisplay` is a private macOS API and may break with a future macOS.
