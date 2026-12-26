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
   hears of the next one). Written: `host/src/updates.rs` (the answer, the comparison, the schedule, the choice kept: common code) and
   `platform::fetch` (the request: macOS' own library; on Linux and Windows the system's `curl` or `wget`, http.rs; the host has no TLS library). To try the menu: `IPD_TEST_LATEST=v9.9.9` stands for
   GitHub's answer. Left:
   - Linux and Windows: to try there (`cargo test the_systems_program -- --ignored --nocapture`, then the menu); wget has not been run at all;
   - the iPad app: the host tells it when it is older than the host's; it is installed from the computer;
   - the releases themselves: the first is 0.3.2, with the source only. The workflow on a `v*` tag only runs the tests: it has to build and attach the
     files, or they are added by hand. The tag has to be `vX.Y.Z`, not marked as a pre-release;
   - installing by itself later, if at all: it needs a check of the signature and, on the Mac, a notarized app.

On the other machines:

- **Windows host** (required; in `main` since 0.3.1). Written and compiled on the Mac (`host/windows/build.sh`). First run on Windows
  2026-12-25: the tests, the bench and the tests on the real screen, pointer, sound and second display pass; with the iPad 4 over Wi-Fi pairing,
  the second display and sound work, over the cable too (2026-12-26). To check: a fresh installation of the driver with the 120 Hz sizes; the stops
  of the iPad 4's Wi-Fi with its AirDrop off, the computer on Ethernet, another channel. "Not run on Windows yet" below means the checks with the iPad that are left. Also left: rare peaks
  of 60-100 ms in capture (partly the pointer); the first frames after a pause take 20-40 ms; Kaspersky reports the sound capture as
  the microphone, and with it on the first sound came 2-6 s late in 2 of 4 test runs (none of 13 with it off):
  1. *The common code on Windows*: compiles; its tests and the bench (`cargo test` in host/) are still to be run there.
  2. *Mirroring, no driver needed*: DXGI Desktop Duplication → D3D11 video processor (scaling, NV12) → the
     Media Foundation H.264 encoder of the graphics card. The cursor is drawn into the picture by us (Desktop
     Duplication leaves it out). Written, not run on Windows yet: first `cargo test the_screen_goes_through_the_encoder
     -- --ignored --nocapture`, then with the iPad (a still screen, video, the lock screen, a resolution change, a
     full-screen game). Left: Microsoft's encoder on the CPU where the card has none; to try: a turned (portrait) screen and the
     choice of the screen.
  3. *Input*: SendInput for touches, the wheel, shortcuts (keys.rs) and text. Written, not run on Windows yet: first
     `cargo test the_cursor_goes_where_it_is_told -- --ignored --nocapture`, then with the iPad (a tap, a double tap, a drag, the
     right button, the trackpad over two screens, scrolling in a browser and in an old program, text in two languages,
     Ctrl+C, the three-finger swipes). Programs run as administrator take no input from a host that is not.
  4. *The second display*: the ready signed Virtual Display Driver (VirtualDrivers, MIT, 26.12.3), installed once with
     administrator rights (`ipd-host --install-display-driver`; `--remove-display-driver` takes it away). Its monitor is always there;
     the host puts it on the desktop for a session only, without rights. Written, not run on Windows yet: after installing,
     with no host running, `cargo test the_second_display_comes_and_goes -- --ignored --nocapture`, then with the iPad (the size and
     the scale of 200 %, a place and a scale chosen in Settings kept, switching to mirroring and back, Ctrl+C and a closed
     console, sleep, two graphics cards). Our own setup of the driver's sizes is read only as it starts.
  5. *Sound*: taken from the programs (process loopback, Windows 10 2004 and later), not from the output device, whose
     loopback some drivers silence together with the speakers. Written, not run on Windows yet: first `cargo test
     the_sound_is_taken_while_the_speakers_are_silent -- --ignored --nocapture`, then with the iPad (music and video in step, the
     switch on the iPad, the volume keys on the computer bring the sound back there, headphones plugged in meanwhile, a host closed
     or killed while muted). Only the default output is muted: a program sent to another one is heard on both.
  6. *The app*: the log in files (`--log-to-file`), Open at Login (for the menu) and sleep are written, not run on Windows yet: the
     iPad goes dark with the computer's screens, a touch wakes them, a laptop's closed lid keeps the iPad's display. The icon beside
     the clock with the menu shared with the Linux host, the pairing question as a dialog, no console window without a terminal, the display driver
     installed from the menu: written as well. To check: the icon on a light and a dark taskbar and at 150 %, the list of iPads
     filling in, the question closing when the iPad gives up, Forget, Open at Login after a restart, the taskbar restarted, shutting
     down with an iPad connected. The list of screens to mirror: with two screens.
  7. *Long-term references*: written (`host/src/ltr.rs`), used where the encoder takes them and says with each frame what it did;
     otherwise keyframes as before. To measure on each card: `cargo test a_decoder_that_missed_frames -- --ignored --nocapture`,
     then the delay on the iPad (more reference frames must not make its decoder wait). Then the installer.
- **Linux after the 2026-12-20 common-code changes**: the live session is done but for a drop mid-drag and a
  dead cable handing over to Wi-Fi. Left from the review of the Linux adapter of 2026-12-18, checked again against the code
  on 2026-12-24 (by reading; the line numbers are those of `f8d2287`), the most useful first:
  1. *Each move of the pointer waits for Mutter's answer* (`Input::call`, linux.rs:1514), and *each typed letter starts
     `gsettings`* (1629). Send moves without waiting; read the layouts once and follow their changes.
  2. *`max_fps` of the client is not kept*: `refresh.max(p.fps)` (linux.rs:547). No effect on the iPad 4 (60 on both sides).
  3. *A RemoteDesktop session that was not started yet* cannot be stopped: Mutter answers "Session not started", so an error in
     `open_cast` before Start (linux.rs:232-291) leaves it until the host ends. Tried on Mutter 50: so it is, and closing the D-Bus
     connection that made it ends it. So: a connection for each cast.
  4. *Small*: PrepareForSleep asked for twice a second instead of its signal (91); fixed offsets into GstBuffer (gst.rs:264);
      SPS and PPS copied on every frame (1024).

  Left open by the fixes of 2026-12-24: the layout to go back to is taken once, so a change made in GNOME's settings during a session is lost
  when the scale is restored; `chunk->size` of a frame is not compared with what the frame needs (what Mutter sends there is not checked).

  Done since the review: a pipeline that breaks on the way, the bounds of frame and cursor, the newest frame for a busy encoder, a
  monitor plugged in during a session, NULL in gst.rs, `failed` atomic (all 2026-12-24); the deadlock of `cur` and `applied`, the sound of another output unmuted, a button held after a drop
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
     within the card (CUDA) is no faster than the download (4.9 against 4.5 ms). 
     A driver that does not answer (2 s for a frame, 5 s to be made) is no longer waited for: VA-API or x264 goes on, NVENC comes back between
     sessions or at a change of quality if it was only busy, and not after a second time. Tried with a stand-in encoder only.
     Several NVENC encoders at once in the process are safe since the small one that is kept first (see "Several iPads on one computer"
     below). Not done: scaling on the CPU when OpenGL is there but fails; a GStreamer pipeline (OpenGL, VA-API) that hangs without an
     error.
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

- **Several iPads on one computer** (planned; asked for 2026-12-24). Decided: three iPads at most. The limits, measured 2026-12-24 (RTX 3060 Laptop, driver 595.112, Radeon 680M,
  Ryzen 7 6800H; streams of 1664×1248):
  - *The crash of libnvcuvid is a bug of NVIDIA's with an exact rule*: it comes when the first encoder of the process is closed while a later one
    lives. Make b, make a, close b, encode with a, wait a second: crashed every time; closing in any other order never (each encoder
    in a thread of its own, one step after another). Not needed for it: long-term references, GStreamer, anything at the same time. One CUDA context for all does not cure it.
  - *The way around*: a small encoder (160×128) made before the others and closed after the last of them. Six threads that make, use and close encoders at random
    for 40 s: 4 crashes in 4 runs without it, 0 in 5 with it. Built in
    (linux_nvenc.rs, FIRST): made with the first encoder, closed 10 s after the last, and its CUDA context serves all. GStreamer's NVENC falls under
    the same rule, alone and mixed with ours (4 crashes in 4 runs of each order, 0 in 4 with the small one), so its pipeline holds it too.
    Not to be done: leaving the process with exit() while an encoder lives; the library's exit handler hangs (the host uses _exit).
  - *NVENC*: 12 encoders at once on the computer (the driver's limit; the small one counts), about 650 frames a second in all: 8 streams at 60 fps
    keep ~3 ms a frame at 70–75 % of the encoder, 11 do not keep 60. ~165 MB of the card's memory for each; with one CUDA context for all ~60 MB, and
    made in ~50 instead of ~110–190 ms.
  - *Before the encoder*: scaling 2560×1920 through OpenGL and downloading: 223, 132 and 76 fps each with 1, 2 and 4 at once, from one source.
    With NVENC this is the narrower place: about 4 iPads.
  - *VA-API on the 680M*: 94, 71, 48, 36 fps each with 1, 2, 3, 4 streams: two iPads at 60 fps. *x264*: 409 with 2, 237 with 4,
    the scaling and the capture not counted.
  Not measured: capture of several virtual monitors from Mutter, Wi-Fi with several streams (one of 17 Mbit/s was too much already), a real
  session with two iPads. Then the rest: a virtual display, sound and input for each iPad.
  Ready for it: the Mac's menu and devices.rs (a list of sessions, each ended by its id). To come with it: the sound switch is one for all
  so far, and the menu ticks every device; it needs one per device, with the computer silent while any of them plays.
- **The new menu on Linux and Windows** (menu.rs, written in the Windows branch, not run there yet). To check on each: `cargo test`; Disconnect over the
  cable and over Wi-Fi with its question, back from the menu over both, "Disconnect All…", the sound to the computer and back, the
  mode (Linux with two screens too), the updates item with `IPD_TEST_LATEST=v9.9.9` and without, the daily choice kept after a restart. On GNOME: how wide
  the menu becomes, and whether three buttons fit into the notification.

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
