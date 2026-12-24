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
5. **Updates through the GitHub releases** (asked for 2026-12-24; best in the first release: a version without the check never
   hears of the next one). The host asks `api.github.com/repos/Jlucblu/ShowMyScreen/releases/latest` at start and once a day (drafts
   and pre-releases are left out there; 60 requests an hour from one address without an account; a User-Agent is required: the
   program's name, nothing about the user), compares the version with its own and shows "Version X is out…" in the menu, which opens
   the release's page. Off in the menu; no answer: silence. The comparison and the menu item are common code, the request is each system's
   own (the host has no TLS library). The iPad app: the host tells it when it is older than the host's; it is installed from the computer.
   Installing by itself later, if at all: it needs a check of the signature and, on the Mac, a notarized app.
   First the releases themselves: there are none yet, and the workflow on a `v*` tag only runs the tests: it has to build and attach the
   files, or they are added by hand.

On the other machines:

- **Windows host** (required). A ready signed virtual display driver instead of our own; DXGI Desktop
  Duplication → Media Foundation H.264 with long-term references; SendInput; WASAPI loopback. The common
  code is ready for it: shortcuts (keys.rs: a platform only posts one key event), held buttons released
  at a session's end, float audio → 16-bit, Bonjour through mdns-sd, Windows socket error codes. Not
  built on Windows yet.
- **Linux after the 2026-12-20 common-code changes**: the live session is done but for a drop mid-drag and a
  dead cable handing over to Wi-Fi. Left from the review of the Linux adapter of 2026-12-18, checked again against the code
  on 2026-12-24 (by reading; the line numbers are those of `f8d2287`), the most useful first:
  1. *An error of VA-API or x264 while running* only goes to the log (linux.rs:1013): the encoder is changed for NVENC and
     OpenH264 alone, so on AMD and Intel the picture stands still and the session goes on. At the end of the stream the loop
     also turns without a pause. VA-API: the next encoder, as for the others; x264: a few tries, then end the session.
  2. *Frame and cursor bounds* in linux_pw.c: `maxsize - offset` wraps when the offset is larger, and `chunk->size` and a
     negative stride are not checked (219-221); the cursor's `bitmap_offset`, `offset` and `stride` are not checked against the
     size of the metadata (164, 186). A bad buffer is read past its end.
  3. *A full queue drops the new frame*: `leaky-type=upstream` (linux.rs:561) drops the incoming buffer, `downstream` the oldest
     (gstappsrc.h); the comment above it wants the latter. An old picture is shown when the encoder is busy.
  4. *A monitor plugged in during a session is switched off* when the scale is restored: `layout` (linux.rs:1421) takes the saved
     layout if its monitors are all there, and does not see that there is a new one.
  5. *Each move of the pointer waits for Mutter's answer* (`Input::call`, linux.rs:1514), and *each typed letter starts
     `gsettings`* (1629). Send moves without waiting; read the layouts once and follow their changes.
  6. *`max_fps` of the client is not kept*: `refresh.max(p.fps)` (linux.rs:547). No effect on the iPad 4 (60 on both sides).
  7. *`then_some` on NULL* in gst.rs:122 and 240: an unref of NULL at every wait without a frame, several times a second on a still
     screen. `then(|| …)`.
  8. *`failed`* in linux_pw.c (46, 96, 451) is written and read by two threads: make it atomic.
  9. *A RemoteDesktop session that was not started yet* cannot be stopped: Mutter answers "Session not started", so an error in
     `open_cast` before Start (linux.rs:232-291) leaves it until the host ends.
  10. *Small*: PrepareForSleep asked for twice a second instead of its signal (91); fixed offsets into GstBuffer (gst.rs:264);
      SPS and PPS copied on every frame (1024).

  Done since the review: the deadlock of `cur` and `applied`, the sound of another output unmuted, a button held after a drop
  (released by the common code).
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
     Written 2026-12-24 (linux_h264.rs), on with `IPD_ENCODER=openh264`, not the default. The tests lose frames anywhere;
     the decoder then shows exactly the encoder's picture.
     First try on the iPad 2026-12-24: the stream was whole, but scrolled text was blurred and left traces for a second.
     Reproduced (scrolled page, 1408×1056, 8 Mbit/s; PSNR while scrolling / at the stop / size): NVENC 40 / 46 dB / 2.1 MB; as
     tried 29 dB, and still 28 dB a quarter second after the stop / 3.8 MB; now (quality rate control, QP at most 36) 36 / 42 dB / 4.9 MB. So NVENC stays better
     for text, at less than half the bits. OpenH264's screen mode finds scrolling (51 dB, 1.8 MB, but 8 ms a frame) and has no
     recovery frames. The QP limit overshoots low rates (2 Mbit/s: about three times while scrolling), bad on a weak Wi-Fi.
     **The iPad 4 takes the recovery frames** (2026-12-24, `IPD_TEST_LOSE=5` with `IPD_ENCODER=openh264`: three frames lost
     every 5 s over UDP, nothing resent): 100 losses in 8 minutes, each repaired by a recovery frame, no keyframe, the
     picture right after it. 300 ms from the loss to the picture (at most 378), nearly all of it the iPad waiting for resends before
     it asks. A slight ripple in the picture stays, from OpenH264's compression at 8 Mbit/s. 
     NVENC called directly (linux_nvenc.rs, NvEncodeAPI 12.0; `IPD_ENCODER=nvenc`) makes recovery frames too: in the same
     tests one keyframe in 1500 frames with one in twelve lost, the pictures equal bit for bit, a recovery frame ~3 KB where the
     keyframe has 13 KB (OpenH264: often as large as the keyframe). On the iPad 4 (2026-12-24, `IPD_TEST_LOSE=5`): 52 losses repaired by a recovery
     frame in 280 ms (at most 358), the picture right, no ripple, text clean after scrolling, the quality switched back and forth.
     **The default on NVIDIA** since 2026-12-24, with a fallback: an encoder that fails is made anew once, then the next one is
     taken (NVENC directly, NVENC in GStreamer, VA-API, x264) without ending the session. The way through the computer's memory stays: measured
     frame by frame (not by throughput, which had said 3.5 ms) it costs under 1 ms, ~8.4 against ~7.7 ms, and handing the picture over
     within the card (CUDA) is no faster than the download (4.9 against 4.5 ms). Not done: scaling on the CPU when OpenGL is there but fails.
  4. *Screen and capture through `evdi` in the host*, switched on by hand; the Mutter path stays.
  5. *Input through `uinput`*: touches, scrolling, keys. It sends key codes only: layouts and emoji need
     their own solution.
  6. *Other desktops*: KDE, X11, then Sway or Hyprland. Then decide what is the default and whether the
     Mutter code goes; NVENC and VA-API stay until the measurements of 3.
  7. *Installation*: a package with the module and the rights for `uinput`, a dependency check at start-up.
- **A host that forgot the iPad** (2026-12-24; done with the Mac): to check with the Linux host once it is updated: after Forget and over a minute the
  automatic return brings up no question on the computer; Cancel on either side; a new iPad.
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
  its defaults on the virtual monitor's hotplug (60 Hz, scale 1.333) and the host restores the panel 20-40 ms
  later. If GNOME draws a frame in between, the panel really changes its mode and it takes a second: about one switch in ten before
  2026-12-24, none in 55 since. Workaround: windowed mode or minimize before connecting.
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
