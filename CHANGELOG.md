# Changelog

What changed, by date (newest first). Open work: [BACKLOG.md](BACKLOG.md).

### 2026-12-26
- **A lost frame is no longer taken for repaired by a keyframe that was in the queue before it (all hosts).** When the link or the computer was late,
  mostly at the start of a session, the queue held a keyframe and the frames after it, and the next one was dropped: the keyframe ended the wait, and
  the frames after the gap went out without the one they need, until the next keyframe. Now the wait begins again at the gap. Found by the bench on a
  slowed-down Mac; with the sender 150 ms late two of five bench tests got such a frame before, none after. Not looked for on the iPad.
- **Version 0.3.2: the license is the GNU GPL 3.0 now,** with a permission for NVIDIA's libraries ([NOTICE.md](NOTICE.md)); up to 0.3.1 it was MIT.
  The programs do the same as in 0.3.1. The tests on GitHub run on Windows too, and the Linux host builds there.
- **Version 0.3.1** for the host and the iPad app. New: **the Windows host** (Windows 11, tried with an RTX 3060 Laptop and the iPad 4): a second display or mirroring,
  sound, touches and the keyboard, over the cable and Wi-Fi, the icon beside the clock.
- **Windows host: the second display runs at 120 Hz, the stream stays at 60.** Windows shows a change there within 8 ms instead of 17. From drawing
  to sending with the mouse moving: 15 ms at 60 Hz (five runs), 8 at 120 (fifteen; medians 8-17 and 4-11); the graphics card is as busy as before.
  The driver reads its sizes as it starts: one installed earlier keeps 60 Hz until `--install-display-driver` is run again. Tried with
  2048x1536 only; the other sizes at 120 Hz and a fresh installation were not.
- **Over Wi-Fi old frames no longer pile up when the link stops (Windows host; the count is common code).** The iPad 4's Wi-Fi stops for 0.1-0.6 s at a time,
  between the router and the iPad (pings to the router: 45 ms at most meanwhile); the frames sent into the stop came all at once and were
  played at double speed. With five frames sent and not shown yet the next one is not encoded, the newest goes after the stop (unshown.rs).
- **The automatic bitrate over Wi-Fi counts late seconds too (all hosts):** a p95 above 60 ms, without lost frames, holds the cap or takes it a step back.
  Both together, the same moving pattern: seconds with a p95 above 60 ms 38 of 154 -> 16 of 157, the worst 709 -> 205 ms; the cap stayed at 8-11
  Mbit/s instead of 11-17. How much each does was not measured.
- **The iPad 4 with a 60 fps video, five minutes each, from the Windows host:** over the cable no second with a p95 above 60 ms (the worst 41), nothing lost, sound
  without a gap, latency 12 ms; over Wi-Fi 41 such seconds of 277, 14 frames lost, 14 gaps in the sound, latency 17 ms. The stops are the radio's.
- **Rejected: the cursor drawn by the iPad, apart from the video** (as OpenDisplay does). It would run ahead of the window it drags, and with
  the cursor in the video the Mac and Linux hosts do not feel late.

### 2026-12-25
- **Windows host: first run on Windows, with the iPad 4 over Wi-Fi.** Pairing by the code, the second display (2048x1536 at 200 %), sound and
  the return without a code work (Windows 11, RTX 3060 Laptop). `cargo test` and the bench pass there; recovery frames are exact on NVIDIA and AMD.
- **Windows host: a finished frame no longer waits for the next one.** Waiting for the screen in Desktop Duplication held the lock of the Direct3D
  device, which the encoder needs to give a frame out. From the screen's change to the frame, one run each on a computer in use: 30 pictures
  a second 17.3 -> 6.8 ms (p95 37 -> 14), 60: 18.4 -> 12.9 (p95 31 -> 19). Rare peaks of 60-100 ms are left. To measure:
  `cargo test --release where_the_time_goes -- --ignored --nocapture`.
- **Windows host: the pictures of the screen set the beat, not the mouse.** A mouse reports hundreds of times a second, and its moves started frames
  by the host's own clock: the picture under the pointer was up to a whole frame old. Now a picture goes as it comes and takes the pointer
  along. On the second display with the mouse moving, from drawing to sending: 22 -> 15 ms (medians of five 4-second runs each, 17-25 before, 4-18
  after). Two runs of twelve moved unevenly, in the one looked at Windows itself showed the pictures 3-36 ms apart. The log's latency now counts from
  the picture, not from the pointer's last move, and every 10 s a "capture:" line tells how many pictures went and how old. To measure:
  `cargo test --release the_picture_keeps_up_with_the_mouse -- --ignored --nocapture`.
- **Windows host: the choice of the screen to mirror, and turned screens.** The menu lists the screens, the choice is kept, and the main one takes
  over when the chosen one goes. Turning is tested on the graphics card only; neither was tried with a second or a turned screen.
- **The log says how loud the captured sound is** ("peak -5 dB", "silent"): packets go out for silence too.
- **Fixed on Windows:** the host's clock is the one Windows stamps pictures with, so the time in capture counts; `--test-picture` no longer
  depends on the display driver.
- **The Mac's new menu on Linux and Windows,** from one description (`platform/menu.rs`): "Devices connected: N", "Show On…" with Disconnect after a
  question and a click that brings back a device resting on the cable, "Sound…", "Display Mode…", "device" where it said "iPad". The icon is
  bright while a device is shown on. Compiled for both on the Mac and the common part tested there; not run on either yet.
- **Check for Updates on Linux and Windows.** The same question to GitHub at start and once a day, asked by the system's `curl` (Linux: or `wget`).
  The answer is a notification on Linux and a dialog on Windows, each with the choice of asking daily. `curl` tried on the Mac; not run on either yet.
- **Fixed: a few frames a second went missing during a video, also over the cable (Linux host).** The host itself left them out: each frame's
  turn was counted from when the last one went, the timer's delay added up, and now and then a picture was replaced by the next one before it was sent
  (56-59 of 60 a second in the log). The turns now keep their own beat and move to the screen's. In the test with a 60 Hz screen 3600 of 3600
  go out instead of 3537, and none waits (8 ms on average before). With the iPad 4 on the cable, the same video: smooth to the eye, latency
  9.4 ms instead of 13.1.
- **The host's memory (RAM) no longer grows with every connection (Linux host).** The C library kept freed buffers of whole pictures for each thread:
  213 MB of the host's own after the first connections, 307 after eight more. They go back to the system a second after a session or a
  capture ends (2-7 ms, nobody is watching then). In a test with 12 new captures and 30 new encoders 31 MB were left instead of 268. With the iPad 4, eight
  changes between the cable and Wi-Fi: 113 MB before them, 110 after.

### 2026-12-24
- **Disconnect from the computer's menu (macOS host, client).** In "Show On…" the device shown on is checked; a click disconnects it after a question,
  "Disconnect All…" does so for all. The computer tells it (ENDED, 0x95), and it does not come back by itself, as after a Disconnect on the iPad.
  On the cable the host leaves it alone too; it is in the menu as "on the cable", and a click brings it back without unplugging. That goes for
  "Charge only" as well. An older client returns by itself. Both links in the tests and on the iPad 4.
- **The Mac's menu regrouped, for several devices to come.** "Devices connected: N" at the top; three lists: "Show On…", "Sound…" (this computer, or
  devices), "Display Mode…" (second display, or the screens to mirror). It says "device" where it said "iPad", but for a device's own name. There is
  still one session at a time: the other devices are grey meanwhile (a click on them did nothing before).
  Tried with the iPad 4: disconnecting over both links, back from the menu over the cable and from the iPad over Wi-Fi, sound, mirroring and back.
- **Fixed: "Show On…" could not reach an iPad that had been on the cable (macOS host).** On the cable the iPad is on the network twice, and the menu
  kept the cable's own address (169.254…), which is dead once the cable is out. The network's address comes first now, and when none known answers
  the host looks on the network again, on each interface; so does the safety net. With the cable in, the search now finds both addresses.
- **Check for Updates in the menu (macOS host).** It asks for the latest release on GitHub and answers in a window, which opens the release's page.
  The app also asks at start and once a day (after 15 minutes again when there is no answer), and the item then says "Version X Is Out…"; the switch
  for that is in the same window. Nothing is installed by itself. The request names the program only. There are no releases yet: tried with GitHub's real answers and with a made-up version 9.9.9.
- **Windows host, seventh step: a lost frame no longer costs a keyframe** where the graphics card's encoder keeps long-term
  references: the next frame refers to one the iPad has shown, as on the Mac. A frame counts as such only if the encoder says so;
  one that does not is answered with keyframes, as before. Compiled on the Mac, not run on Windows yet.
- **Windows host, sixth step: the icon beside the clock and its menu,** the same as on Linux; both are now drawn from one description
  (`platform/menu.rs`, `questions.rs`). Pairing and Forget ask in a dialog above the other windows, where Return does not agree; the
  pairing one closes when the iPad gives up. Without the display driver the menu offers to install it. Started from Explorer
  or at login the host has no console window and logs to a file. Compiled on the Mac, not run on Windows yet; Linux type-checked only.
- **Windows host: sleep and the log.** The iPad goes dark when the computer's screens sleep and a touch wakes them; with a laptop's lid
  closed the iPad's display stays. `--log-to-file` writes the log to `%LOCALAPPDATA%\ipad-display\logs`, a file a day, a month kept.
  Compiled on the Mac, not run on Windows yet.
- **Windows host, fifth step: sound.** What the programs play goes to the iPad while the computer's output is muted; another output
  that becomes the default is muted as well, and turning the sound on at the computer brings it back there. The output is unmuted when the
  session ends, the console closes, or, after a killed host, at the next start. Compiled on the Mac, not run on Windows yet.
- **Windows host, fourth step: the second display.** `ipd-host --install-display-driver`, once, as administrator, downloads the signed
  Virtual Display Driver (VirtualDrivers, MIT; a fixed version, its SHA-256 checked) and gives it the iPads' sizes. For a session
  the host puts its monitor on the desktop in the iPad's own pixels at a scale of 200 %, and takes it off afterwards; where it stood
  and a scale chosen in Windows' settings are kept. The iPad switches between it and mirroring without a new session. Without the
  driver the iPad shows the computer's screen as before. Compiled on the Mac, not run on Windows yet.
- **Windows host, third step: input.** Touches, the trackpad (over all the screens, with the iPad's own acceleration only), the wheel
  in small steps, shortcuts by the key's place on the keyboard, text in any language whatever the layout. A second tap within 12 points
  lands on the first one's place: Windows counts a double click only within 4 pixels. Three-finger swipes: the desktop beside, Task
  View, show the desktop. Compiled on the Mac, not run on Windows yet.
- **Windows host, second step: mirroring.** The main screen goes to the iPad: Desktop Duplication, the pointer drawn in by us, scaling and
  colours on the graphics card, its own H.264 encoder (NVIDIA, AMD or Intel, whichever card the screen is on). The stream takes the
  screen's shape; the bitrate, the stream mode and keyframes change in place. No sound yet, only the main screen, not turned.
  Compiled on the Mac, not run on Windows yet.
- **Windows host, first step:** the common code compiles for Windows, on the Mac too (`host/windows/build.sh`); the `.exe` needs only
  Windows' own libraries. The clock of the log is Windows' own, the computer's key is in `%LOCALAPPDATA%` (it stays on
  this computer). No screen, sound or input yet, and not run on Windows yet.
- **No pairing without the code (all hosts, client).** An iPad the computer had forgotten still knew the computer and said yes at once, with no
  code asked. The computer's question came up all the same: Pair let the iPad in with nothing compared, and the question stayed for up to 110 s
  after the iPad had hung up. A yes within a second is now refused without a question, always and not only for a minute after a no or Forget;
  that pause is gone. With a new iPad the computer's question comes up a second later than before. With `--pair` nothing changes.
- **The iPad learns that the computer has forgotten it (client).** Returning by itself, it says so at once, drops its side of the pairing and
  stops dialing (it dialed every few seconds); the computer is "New" in the list, and picking it pairs with the code. If the iPad has not noticed yet
  and its user picks the computer, it asks for the code after a second without an answer. Tried on the iPad 4 with the Mac, both new: an automatic return
  after Forget brings up no question, Cancel on either side closes the other's, pairing again works. The Linux host is not tried yet. An older host still brings up its question on an automatic return.
- **Recovery frames from NVENC (Linux host), the default on NVIDIA.** The host calls the encoder directly, with long-term references,
  which GStreamer does not offer. In the tests, with frames lost anywhere, the pictures after a recovery frame are equal bit for bit and it is
  about a quarter of a keyframe. Tried on the iPad 4: 52 losses made on purpose, the picture right after each, sharp and without the
  ripple of OpenH264. Under 1 ms a frame slower than through GStreamer (`IPD_ENCODER=nv` goes back to that).
- **An encoder that fails is replaced (Linux host).** It is made anew once, then the next one goes on in the same session: NVENC, NVENC through
  GStreamer, VA-API, x264. Until now only GStreamer's NVENC had a fallback.
- **A graphics driver that hangs no longer stops the picture for good (Linux host).** The encoder runs in a thread of its own; after 2 s without
  an answer another encoder goes on in the same session. One that was only busy is used again from the next session or change of quality on.
  Tested with an encoder that hangs on purpose, not with a real hang.
- **Fixed: a crash inside NVIDIA's library when two NVENC encoders were alive (Linux host).** Seen in the tests only, in about half of the runs; now
  there is one at a time, and 32 runs passed. A host with one iPad has only one.
- **Several NVENC encoders at once, for several iPads to come (Linux host).** The crash has an exact cause: NVIDIA's library does not bear that the first encoder
  of the process is closed while another lives. A small one is now made first and closed last, for GStreamer's NVENC too, and the limit of
  one at a time is gone. An encoder is also made in ~30 instead of ~160 ms, which a change of quality waits for. 10 runs of the tests and 4 of a
  stress program without a crash; there is still one session at a time.
- **The iPad's address on the network comes first (Linux host).** An iPad that was on the cable announces the cable's address too, which is dead once
  the cable is out; "Show On" and the safety net could pick it. Found in the code and tested there, not seen on the iPad.
- **A larger icon in the top bar (Linux host).** It fills its space like the system's own icons, with thicker lines, and is dimmed less while no
  iPad is connected.
- **From the review of the Linux host.** Each found by a test that failed first, but for the last one:
  - a busy encoder gets the newest frame next; the queue kept the old one and dropped the new;
  - an encoder pipeline that breaks on the way is made anew, then the next encoder is taken, also for VA-API; when x264 breaks four times the
    session ends and the iPad connects again. Before, the picture stood still on AMD and Intel;
  - a monitor plugged in during a session stays on when the host restores the scale of the iPad's display;
  - a frame or cursor image that reaches past the end of its buffer is skipped (also: an atomic flag, no unref of NULL).
- **Recovery frames on Linux, on trial (host).** `IPD_ENCODER=openh264` encodes on the CPU through OpenH264 with long-term
  references: after a loss the next frame refers only to a picture the iPad has shown, instead of a whole keyframe, on any graphics card
  (OpenGL scales). In the tests frames are lost anywhere, one in twelve, and the decoder then shows exactly the
  encoder's picture; one keyframe in 1500 frames. 3.4 ms a frame at 1664×1248. NVENC stays the default. The first try on the iPad 4 showed blurred text while scrolling and traces of
  it for a second after; the rate control is another one now and the page is clean at once in the measurements, but NVENC is still
  sharper at less than half the bits. On the iPad 4 a slight ripple remains.
  The recovery frames work there: `IPD_TEST_LOSE=5` (new, all hosts) loses three frames every 5 s on purpose, and in 8 minutes a
  recovery frame brought the picture back all 100 times, without a keyframe.
- **The pairing question on the computer closes when the iPad gives up (all hosts).** After Cancel or a third wrong code the iPad
  said no at once, but the host did not read it while its own question was open, up to 110 s. Such an iPad may ask again
  at once. Tried with the iPad 4 and the Mac; the Linux part is compiled, not run.
- **Trusted Devices in the menu (macOS host)**, as on Linux: the paired iPads, each with Forget, which asks first. Return does not
  forget by accident, Esc cancels. "Show on iPad" lets an iPad declined or forgotten a moment ago ask again. Tried with the iPad 4,
  over Wi-Fi and the cable.
- **The scale no longer jumps for a whole second (Linux host).** When the virtual monitor came, about one time in ten the
  computer's screen stayed at the wrong scale and 60 Hz for a second. Measured on D-Bus: the host asked in time, but GNOME had
  drawn a frame first, so the panel really changed its mode. The host asked for the layout twice before it put it back; now
  the answer that shows the new monitor is enough, and the request is out 3 ms after GNOME's signal, not 11. In 55 switches
  GNOME had it done in 40 ms at most.
- **The iPad's code question closes when the computer says no** (client). It stayed up to 110 s after Cancel on the computer: the
  refusal had come, but nothing read the connection while the question was open. Now it closes at once, also when the computer goes away.
  Tried on the iPad 4 with the Mac.
- **Trusted Devices in the menu (Linux host):** the paired iPads, each with Forget, which asks first (a notification with
  Forget and Cancel, as on the iPad). A forgotten one has to pair again: its session over Wi-Fi ends, one over the cable
  goes on, and the host does not call it back. Tried with the iPad 4, over Wi-Fi and the cable.
- **A declined iPad does not ask again at once (all hosts).** An iPad that still knows the computer returned every few seconds
  and put the question up again each time. After Cancel, no answer or Forget the host refuses it for a minute without
  asking. One whose user types the code in may ask at once: its answer takes over a second, which tells them apart.
  "Show on iPad" in the Linux menu lifts the pause too. Tried with the iPad 4 and Linux. The question on Linux says what it means when the iPad asks no code.
- **The disconnect timer is off in a new session (client).** It was remembered, over a restart of the app too, and went on in every
  session. Now it is off after Disconnect, a picked computer, another computer over the cable, a break of over 2 minutes
  or a restart of the app. A short break by itself (cable to Wi-Fi, the computer's screens asleep) keeps it. Tried on the iPad 4.
- **The countdown shows its last seconds (client).** The number changed up to a second late, so the session seemed to end at 2 s;
  now it changes on the second and the session ends after 1. Tried on the iPad 4.

### 2026-12-23
- **A dead cable is noticed after 2 s, not 5 (client, host).** When the cable fell silent, the iPad kept the still picture for 5 s before
  it connected again or went over to Wi-Fi. The host now keeps pinging while it makes the virtual display (leaving mirroring takes it up
  to 2.3 s), so the shorter wait does not end a good session. An older host with this client may drop the cable there once and
  come back. Tried with the iPad 4 and the Mac: leaving mirroring twice keeps the session, a pulled cable is on Wi-Fi in 2 s.
  A cable that falls silent while plugged in has not come up since.
- **Open at Login and Open Log in the menu (Linux host),** as on the Mac. The first writes an autostart entry with the
  options the host runs with now (but not `--pair`). With `--log-to-file`, which the entry has, the log is
  `~/.local/state/showmyscreen/host.log`: one file a day, a month kept. Started from a terminal the host logs there as before.
  Tried: after a new login the host is there, its menu too, and the iPad connects over the cable.
- **The pairing code on the screen (Linux host).** A notification of the desktop shows the code, with Pair and Cancel for a
  new iPad, and stays until it is answered or no longer needed; the code is out of the log then. Before, a host without a
  terminal could only refuse a new iPad or, with `--pair`, let in any. Without a notification service that has
  buttons it is the log and the terminal as before. Tried with the iPad 4: the code for an iPad that forgot the computer, a new iPad let in.
- **The cable's first connection no longer hangs for 6 s (all hosts).** Right after the cable goes in, iOS sometimes loses a
  connection it has just accepted (its driver says so in `usbmuxd`'s log, at each of the three hangs of the day), and both ends waited 5 s, then
  paused for one more. The host now waits 1 s for the iPad's first message and connects again at once. Tried with the iPad 4 and
  the Mac: the connection was lost once more, the next one took over by itself.
- **Forgotten, overtaken and cancelled connections (client).** Found by the same review. A computer forgotten while it was
  connecting no longer gets in without pairing. A pick replaced by another one asks no code and pairs with nobody, and
  does not end the session of the newer pick; neither does a cable or a knock allowed to replace the one before. A change of
  stream mode without an answer restarts only the session it was asked in. A question stays lit when the computer goes to sleep. Disconnect (the timer's too) also drops a computer still being reached.
  A typed address that fails after the menu was closed is told on the address page. The rules are in
  `IPDDialTicket.c`, with tests. Tried on the iPad 4: quick changes between the Mac and Linux end at the last pick, with no return by
  itself. A computer connects in 10–130 ms, so a pick still being dialed is hard to catch by hand: that part rests on the tests.
- **Questions one at a time (client, host).** Found by a review. Two questions on the iPad could close each other, or the
  disconnect timer's window take a pairing question with it: now they queue, a question goes before the timer, and
  a timeout closes only its own. An answer counts at the tap, not after the window has faded: "Continue" in the timer's last second,
  a code typed in as the time runs out. A wrong code leaves the window open with an empty field and says how many attempts are left. On the Mac each iPad waiting for a code has its
  own window, and the code stays out of the log there (on Linux the log is still the only place that shows it). Pasting into the
  middle of an address leaves the caret after the paste. Tried on the iPad 4: three wrong codes with the attempts left, connecting
  by address, the cable's question during another computer's session; the timer next to a question not yet.
- **`--no-bonjour` (all hosts):** the computer does not announce itself, iPads do not list it and connect by its address.
  On the Mac: `open -a "ShowMyScreen Host" --args --no-bonjour`. Tried with the iPad 4 and the Mac: connecting by address, pairing
  with the code, the automatic return by the remembered address.
- **Version 0.3.0** for the host and the iPad app.
- **A new menu (client).** Three tabs: Broadcast (stream mode, bitrate, sound output, screen, timer), Control
  (trackpad, view only, pointer speed, panel position, gestures) and Details. New in it: connecting by an address,
  automatic connection as a switch, the list of trusted computers with Forget, each indicator over the picture on
  its own with a preview, diagnostics, a connection log (kept while the app runs), about and licenses. A hold on the
  panel's gear, trackpad, speedometer or statistics button opens its page. The line over the picture has all
  its values, each with a switch. `make menu-preview` renders the pages on the Mac. Tried on the iPad 4: the stream modes,
  bitrate, sound, mirroring and view only work.
- **The menu after its first try (client).** A row, card, tab or button lights up at once under the finger (the list
  held quick taps back, so nothing showed; the tabs and Close/Back had no light at all). The speedometer's needle turns smoothly from where
  it stands, on the panel too (in the menu it jumped to the end first). p95, capture and encoding, RTT, dropped frames and
  the bitrate's cap are back in the line over the picture. The address and
  the port on "By address" are dim examples in empty fields (no port typed in: the host's own), the keyboard opens with the page. About always has "Signed until": no expiry under the jailbreak.
  Tried on the iPad 4.
- **By address: the page stays (client).** After "Connect" the address page keeps its Back button and says under the
  address what comes of it; before, it jumped to the computers with no way back. A connection that failed is told in
  red. Close, Done and Back light up over their whole end of the header. Six and
  twelve computers rendered on the Mac: the menu stays on the screen and scrolls. Tried on the iPad 4.
- **The pairing code is typed in on the iPad (client, all hosts).** The iPad showed the code itself and one "Allow" let
  in any computer; now only the computer shows it and the iPad compares what is typed (three tries). A host that
  still knows an iPad which has forgotten it agreed without a word, so there was no code to compare: it shows the code
  whenever the iPad's answer takes over a second (a window on the Mac, the log on Linux). The messages on the wire are
  the same, but a host before this version shows no code in that case. Tested with ipd-probe on the Mac and on the
  iPad 4 with the Mac.
- **Questions in the menu's look (client).** The disconnect timer, the pairing code, a cable or another computer asking
  for the iPad, Forget and Disconnect use a window of the app's own instead of the system's. The timer counts its last minute
  down within the chosen time (it added one before), and the corner shows the time to the end. The address field puts the
  dots in by itself and shows what is still to be typed as dim zeros; so does the code's, in two groups as on the computer; "Connect" works once all six digits are there, a seventh is not taken.
  A failure with a typed address is told only on the address page. Tried on the iPad 4.
- **Forget says what follows (client):** connecting over Wi-Fi will need pairing again; a session over Wi-Fi ends, one over the
  cable goes on, since the cable needs no pairing. What is wrong with an entry is told apart: the code, the address (with an example) or the port. The
  port's field takes nothing over 65535. The address ends at the right edge, as the port does. Tried on the iPad 4.
- **Many computers (client):** on the Computers page only the computers scroll, the paired ones first; "Connect by
  address", "Connect automatically", "Trusted computers" and "Disconnect" stay in sight. The connected computer's address
  and port are under its name. Tried on the iPad 4 with a few computers, rendered on the Mac with 6 and 12.
- **A test build (client):** `make -C client ios DEV=1` (also with `install-ssh`) adds a two-minute disconnect timer and
  "test" after the version in About. The disconnect timer's question and its answer are in the host's log now.
- **Connecting: the last pick counts (client).** Dials are numbered, so an older one or the automatic return cannot
  overtake a newer pick or end a session that started meanwhile; a declined pairing is reported; a failed switch
  keeps the running session's disconnect timer. The last computer is remembered with its address, for networks
  where Bonjour does not reach.
- **"auto" is one choice for the cable and Wi-Fi (client).** Chosen on one link, it is on after a change to the other
  too; leaving it leaves it on both, and each link has its own step again. The button's bars are the automatic
  steps of the link: five over Wi-Fi, one over the cable (40 Mbit/s, the
  decoder's limit), all with round ends now. Checked on the iPad 4: on over changes both ways, off after leaving it.
- **A new statistics icon (client):** outlined bars with round ends; on, they are blue with the blue faintly inside.
- **Mirroring without bars in the picture (Linux host),** as on the Mac: a 2560×1600 screen goes as 1664×1040 instead
  of 1664×1248, and touches are mapped by the iPad's own shape. A stream size rounded to whole pixels makes no
  thin bars either (1366×768 goes as 1664×936). Tried in a separate headless GNOME with both screens: switching
  both ways, starting in mirroring, where the cursor lands; not with the iPad yet.
- **The computer's screen is at a wrong scale for a moment only (Linux host).** When the virtual monitor appears, Mutter
  does not know this set of monitors (its serial is new each time) and gives every screen its default scale. The
  host put it back only once the capture had its first frame: 0.13 s at a start, 0.52 s after mirroring, which
  makes a new virtual monitor at every switch. Now it does so as soon as the monitor is there: 12-83 ms on the bench.

### 2026-12-22
- **Mirroring without bars in the picture (macOS host).** The stream takes the shape of the mirrored screen
  (1440×900: 1664×1040 instead of 1664×1248; balance 1408×880, low latency 1280×800), the iPad draws the bars.
  As sharp as before with 17 % fewer pixels to decode; the bars cost almost no bitrate, so that hardly changes.
  Touches are mapped by the iPad's own shape. It follows a change of the screen or its resolution. No new
  client needed. Tried on the iPad 4 over Wi-Fi: switching both ways,
  touches in the corners, the three stream sizes, reconnecting while mirroring. Known: at a switch the picture
  looks squeezed for a moment (the new size arrives before the other screen's first frame). Not tried: the
  cable, a change of the Mac's resolution.
- **Trackpad: tap, then at once move, to select text or drag (client).** Only a long press then a move did it.
  The move goes on with the tap's own press, so text is selected by letters, not by words as after a double
  click; for that a tap in trackpad mode is released 0.2 s later. Two taps are still a double click. Direct
  touch is unchanged. Checked on the iPad 4.
- **An automatic bitrate cap (host and client).** After the highest step the panel's bitrate button offers "auto":
  the cap follows the link. Over Wi-Fi it starts at 8 Mbit/s and goes up to 11, 14, 17 and 20 when the picture
  fills it and the link was calm for 10 s; a step that brings a queue or lost frames is taken back and tried
  again after 1, 2, 4 … 10 minutes. Three bad seconds in ten lower it later too, never below 8 (the rate control
  goes lower, as before). Over the cable it is 40, what the decoder takes. The size of the picture is not
  touched; the defaults stay 20 and 8. In the logs so far 5 % of the seconds were bad at 8, 20 % at 14, 35 % at
  20. An automatic mode by the decoder's load (R4 033) is dropped: an estimate over ~16 hours of moving video in
  the logs found no overloaded second. The button shows "auto" over five bars, lit up to the cap's step (all over
  the cable). Tried on the iPad 4 over Wi-Fi, ten minutes of video: 8 → 20 in three minutes of a filled stream,
  back to 14 when the link got worse, up again; latency 5-9 ms at every step.
- **A menu in the top bar (Linux host),** the same as on the Mac: the state, Show on iPad, where the sound plays,
  second display or mirroring (with several screens, a list of them), Block Input from iPad, Quit; in Russian or
  English, as the desktop. It is a StatusNotifierItem: Ubuntu, KDE and others show it as they are, plain GNOME needs
  the AppIndicator extension; without a tray the host runs as before. Not in it: the log and opening at login (the
  host runs from a terminal). Tried by clicking in a separate headless GNOME; with the iPad 4, Show on iPad and Quit.
- **No step above 40 Mbit/s: the iPad 4's decoder has no room for it.** decode-bench on a busy picture that
  fills the bitrate (`BUSY=12 host/macos/stream-sample.sh`, new), a minute at 60 fps each; a frame has 16.7 ms.
  P-frame median / p95 at 1664×1248: 8 Mbit/s 14.6 / 15.5 ms, 20: 14.8 / 15.8, 40: 15.2 / 17.2 (keeps up),
  50: 16.6 / 17.4 (74 ms behind after a minute), 60: 17.3 / 20.4 (4 s behind). At 1408×1056, 40: 13.2 / 14.4,
  50: 14.4 / 15.9, 60: 15.2 / 17.4 (all keep up).
- **Logs:** while the Mac's screens sleep, "the display is gone" is written once, not every second; the power
  line comes in every session. Checked with 0.2.21 on the iPad 4: half an hour over the cable (6.3 ms, no
  rate cuts), and the picture returns after the Mac's screens slept.
- **Mirroring on the Linux host.** The iPad shows the computer's screen, switched on the iPad while the session
  goes on (0.5–0.9 s on the bench). The virtual monitor goes meanwhile and comes back after; a host that starts in
  mirroring makes none, so the computer's screens are not touched. A screen of another shape is shown whole, with black
  bars. The screen is the main one: the menu (above) chooses another. Tried in a separate headless GNOME
  (also at scale 1.25) and on the iPad 4 over the cable: ten minutes, both ways while running, ~10 ms, no frame
  dropped; unplugging the mirrored screen is not tried. The first try on a real screen got no picture: a full-screen window goes to the screen directly, and Mutter then hands frames only as
  DMA-BUF, not in plain memory. The computer's screen is now taken that way and read back through EGL
  (linux_gl.c), on the card GNOME draws with. If mirroring still cannot start, the iPad gets a second display.
- **A missing picture is no longer blamed on NVENC (Linux host).** It switched the host to VA-API for good.
- **The cursor stays after the capture reconnects (Linux host).** Mutter sends its image once per stream, so
  after a reconnect to the same stream only its position came, and the cursor was invisible until it changed its shape.
  The last image is now kept.
- **Trackpad mode crosses to the computer's screens (Linux host).** The cursor was held on the iPad's display;
  it now moves on from where it is, over every screen, as on macOS, and clicks and scrolls there.
- **Scrolling is a smooth wheel, not a touchpad (Linux host).** As a touchpad's: Firefox, never told that a
  gesture had ended, ignored every scroll after the next page or tab; Firefox moved the page 4 times the
  fingers' way and GTK 2.5; VTE terminals took every pixel for a wheel click in full-screen programs (160
  clicks for an ordinary swipe). Telling the end cured Firefox, but apps then added momentum of their own. As a
  wheel (10 units a click) the page follows the fingers (GTK 0.9×, Firefox 1.3×), measured with recorded
  gestures in a separate headless GNOME. The iPad's momentum ends when the mouse takes the cursor to another
  screen: the rest of it used to scroll the window there.
- **The stream mode is switched in place (Linux host).** Each switch ended the session, and one shorter than
  10 s counts as a failure: the cable waited 1, 2, 4 … 16 s and the iPad went over to Wi-Fi meanwhile. The
  encoder is now made anew at the new size (~200 ms); the session, sound and input go on.
- **Sound turned on at the computer leaves the iPad (Linux host).** Unmuting the computer while the iPad played
  gave sound on both. The switch now follows, and another output that becomes the default (headphones, HDMI) is
  muted as well; each output gets its own state back.
- **No hang on a bitrate change during a capture rebuild (Linux host).** Two locks were taken in opposite
  orders; a test hung on it before the fix.
- **The bolt in the overlay only when the iPad really charges.** iOS reports "charging" to apps on a port too weak
  for the iPad (0.5 A, the Linux machine), while its own status bar says "Not Charging". The app now asks the
  power driver whether the source can charge the iPad; where iOS does not let it, the level falling on the cable
  tells. Then the battery shows its level instead of the bolt. The driver's answer goes to the host log.
  Checked on the iPad 4: the level at once on the Linux machine's port, the bolt back on a real charger.
- **iOS 9.3 and the iPad 2, mini and 3: support added, not tried on a real device.** One app for both processors
  (armv7 for these, armv7s for the iPad 4) and for iOS 9.3 and later. The eight calls that iOS 9 does not have
  (timers and threads with blocks, a clock) are replaced; the build fails if a newer one appears, and the
  finished package is checked for both processors and the oldest system.
- **The iPad says what it can show, and the host fits the display to it.** HELLO carries the screen's scale and
  the decoder's highest H.264 level (iPad 4: 4.2, as measured; iPad 2, mini and 3: 4.1, as Apple states, not
  measured). iPad 4: as before, 1024×768 HiDPI and 1664×1248. iPad 3: the same display, 1152×864. iPad 2: a
  plain 1024×768 display, sent pixel for pixel. An iPad that needs another display than the kept one gets a
  new one after the usual 3 s. Not tried on the devices yet.
- **Mirroring: pick the screen, and it is remembered.** With several screens the Mac's menu lists them
  (Mirror Screen ▸); the choice and the mode are kept across restarts of the host. If the mirrored screen is
  unplugged, the main one takes its place, and the chosen one returns when it is back. A host that starts in
  mirroring no longer makes the virtual display only to remove it at once. Checked on the iPad 4 with one
  screen: kept across a restart, touches, back to the second display. Several screens: not tried yet.
- **UDP given up in mid-session:** one frame that referred to lost ones could still go out over TCP; the
  picture now starts over TCP with the keyframe (found by the test bench).
- **Version 0.2.21** for the host and the iPad app (they said 0.1.0 and 0.1).
- **A test bench without a screen or an iPad:** `cargo test` starts the real host with a made-up picture
  (`--test-picture`), a link that delays, loses and goes silent, and ipd-probe, which checks that a decoder
  could show every frame: TCP, UDP, 2 % loss, 4 s of silence, a dead UDP path, a reconnect and typed text,
  the cable, the cable taking over from Wi-Fi, a pairing nobody confirms. It runs on
  127.0.0.1 beside a working host. GitHub Actions runs the tests by hand or for a version's tag.
- **The picture is sharp at once after the app comes back from the background (host).** With the app hidden no
  frame was confirmed, which counted as congestion: the bitrate sank to 2 Mbit/s and climbed back for half a
  minute after the return. While the iPad answers but shows nothing, the rate now stays.
- **The bitrate cap is a setting (host and client):** a button on the floating panel steps it in the running
  session (STREAM_RATE): 8, 20, 40 Mbit/s over the cable, 8, 14, 20 over Wi-Fi. The defaults stay 20 and 8, each
  link keeps its own choice, and the host still goes below the cap on congestion. Older hosts: no button.
- **A short freeze of the computer no longer costs frames and sharpness over the cable (host).** The Mac
  itself stops for 60-150 ms when busy (a program apart from USB and the iPad stopped at the same moments);
  the 3-frame queue overflowed, 4-5 frames were lost and the bitrate cut by 30 % for seconds. Over the cable
  the queue now holds 8 frames (~130 ms; empty while all is well) and only three bad seconds in a row cut
  the bitrate. Wi-Fi is unchanged. The regular pauses, every ~55 s, came with a video tab of Yandex Browser:
  the same video in Safari ran 5 minutes at 1664×1248, 60 fps, without a lost frame.
- **WindowServer crash on a host restart (macOS host).** Restarting the host with an iPad connected removed
  the virtual display and made it again a second later; WindowServer hit the same menu-bar assert as on
  2026-12-12 and 12-15 and took the whole login session down (12:41). The 3 s pause between displays was
  only kept within one process: it now counts from the host's start too, and leaving mirroring right after
  entering it waits it out as well (without blocking the stream). It lowers the risk; the bug is macOS's.
- **Quick stream mode taps (host and client).** Many taps in a row restarted the session over and over
  (each request's 1.5 s timer saw the next request unanswered), left a green picture with stripes (the
  writer, told of the new size after the new encoder had started, forgot its SPS/PPS and the keyframe was
  decoded with the old ones) or a frozen one (it passed the new keyframe, then waited for another), and a
  later loss could break the picture into stripes (acknowledgements of the old encoder's long-term
  references reached the new one, whose tokens start over: they are tagged with the encoder's generation
  now, ipd_ltr.h, tested). Checked on the device: dozens of taps, the picture comes back every time.
- **Pauses of the stream over the cable are timed (client, R4 033):** a host log line tells waiting for data
  from the display layer and the handling of a message ("pauses over 40 ms in 10 s"). 1664×1248 at up to
  40 Mbit/s, 5.5 minutes: the layer took a frame in 5 ms at most and was never "not ready"; five pauses of
  71-84 ms were all waiting for data, 54-56 s apart. Cause not found yet.
- **The display layer is watched (client, R4 033 step 1):** a host log line when it was not ready for more
  frames ("display 10 s / 60 s"). So far 0 of ~1500 frames a minute, also at 1664×1248 with video.
- **Coarser keyframes, decoded 11 ms faster (macOS host, R4 028).** A keyframe the host forces (after a
  loss, on a request) has its lowest QP raised to 30; the frames after it refine the picture. decode-bench
  on the iPad 4 (1664×1248): 276 → 156 KB, 30.5 → 19.5 ms; P-frames unchanged (14.5 ms). The plan's
  shorter rate window changed nothing: VideoToolbox's low-latency rate control does not apply
  DataRateLimits to keyframes, and the bitrate hardly moves their size.
- **A still screen sharpens until it is done (macOS host, R4 029).** The last picture of a still screen was
  encoded again twice; now on (up to 10, 120 ms apart) while the encoder still adds much (a frame of
  4 KB or more). rest_check.m: a busy picture at 8 Mbit/s stopped at 32 dB, now reaches ~40 dB in 0.7 s,
  no frame larger than a moving one; text was sharp already. One frame made sharp at once was a
  keyframe's size and the next one was dropped: not taken. On the device: text builds up in a quick
  mosaic that does not bother; pictures look as before.
- **"Host is down" on a TCP write no longer ends the session (macOS host).** macOS queues the bytes and
  only then reports it (the iPad's Wi-Fi gone for a moment); the session ended (2026-12-20 04:56, the
  virtual display made anew). Writes now take no more than the send buffer has room for, and one that
  reports it counts as written.

### 2026-12-21
- **Input lock, "view only", from either side (host and client).** A padlock in the floating panel locks
  input from the iPad; on the computer, "Block Input from iPad" / "Блокировать ввод с iPad" in the host's
  menu (a check mark: locked here; a dash: locked on the iPad only). INPUT_LOCK (c2h 0x1E, h2c 0x8F) carries
  two flags; while either is set the host drops pointer moves and presses (TCP and UDP alike), scrolls and
  keys, and releases a button held when the lock began. The iPad sets and lifts only its own lock and
  cannot lift the computer's ("Locked on the computer"); lifting the computer's lifts both. The iPad's
  lock is cleared when its session begins and ends, but only by the latest session (a cable session takes
  over from Wi-Fi before the Wi-Fi one has ended), and the iPad sends it again on every connect; until
  the host reports it, older reports do not flip the padlock back (tested on the host). Locked, the
  keyboard closes and the keyboard and trackpad buttons dim; the panel and pinch zoom still work.
  Checked on the device (iPad and Mac locks, switching links).
- **Mirroring the computer's screen (macOS host, client).** The iPad shows either the second display or
  the Mac's main screen, switched in the host's menu ("iPad as Second Display" / "Mirror This Screen") or
  in the iPad's menu ("Screen", only from a host that can switch); the last switch wins, without a new
  session (DISPLAY_MODE, c2h 0x1C / h2c 0x8D). Mirroring removes the virtual display and captures the main
  screen into the same stream, fitted whole with bars; touches are mapped past the bars (letterbox,
  tested). Checked on the device.
- **Trackpad mode (host and client).** A panel button switches one finger from direct touch to a
  trackpad: the real cursor moves from where it is (POINTER_REL, c2h 0x1D, TCP), taps, double taps and
  two-finger taps click there, hold and move drags, two fingers scroll there. A host that cannot move its
  cursor itself works positions out from the last one (tested). Remembered on the iPad.
- **Floating panel (client).** A three-finger hold opens a dark capsule of buttons at the chosen side or
  the edge nearest the fingers (ui-sketches 002, 004): menu, keyboard, trackpad, stream mode, statistics,
  padlock, disconnect; a tap outside closes it, and it fades away by itself after 6 s without a touch.
  A press shows a light circle; stateful buttons show their state by colour (blue on, the padlock amber
  `#e6930f`) and the statistics also by shape (the tallest bar in the middle). The stream mode's
  speedometer reads as speed: full sharpness on the left, balance on top, low latency on the right, with a
  comet's-tail trail behind the needle that grows to the right; the buttons step it right. A toast that
  would cover the panel at the bottom goes above it. Geometry in C with tests (IPDPanel.c).
- **A third stream mode, balance (host and client).** The decoder bench (10 min each, 60 fps) found
  1664×1248 without headroom (P-frame p95 15.3 ms of 16.7), 1440×1080 steady (13.2 ms, keyframes 19 ms
  instead of 34) and 1280×960 steady (11.7 ms). Balance is a stream of at most 1440×1080 with the screen's
  exact aspect ratio and whole macroblocks (1408×1056 for the iPad 4; HELLO bit 4, sent with bit 3 so an
  older host gives its low-latency stream).
- **A stream mode changes the stream's size in place (host and client).** Changing full sharpness,
  balance or low latency restarted the session; now only the host's stream changes (STREAM_MODE, c2h 0x1B /
  h2c 0x8C): a new VideoToolbox session of the new size, capture reconfigured in place, a keyframe next; the
  display, the sound and input go on. A host that cannot (Linux today, or an older one: no answer in 1.5 s)
  gets a new session as before.
- **A cable session no longer freezes on its first CONFIG (host).** Two locks taken in one expression
  waited for each other and the writer stopped before the first frame.
- **Host app signing (macOS).** make-app.sh without SIGN_ID signs with the project certificate when the
  keychain has it (an ad hoc build lost Screen Recording on every rebuild) and keeps one copy of the app.
- **Trackpad: a smooth acceleration curve and a pointer speed slider (client).** One finger moves the
  cursor with a gain that grows smoothly with the finger's speed, like a Mac's: exact when slow (1:1 at
  the middle setting), about 1.9× at 700 pt/s, up to 2.8×, no step between (ipd_pointer_gain; the speed
  is smoothed over ~80 ms and starts from rest at every touch; tested). Before, the scroll's ramp up to 3×
  overshot, 1:1 was slow over long ways and a fixed 1.5× sped up too soon. "Pointer speed" in the menu
  (after "Panel position", remembered) moves both ends: at rest 0.6–1.4×, the cap 1.6–4×.
- **Trackpad across all screens (macOS host).** The cursor goes on from where it is over every screen,
  as with the Mac's own trackpad: across to a screen it touches, along an edge with nothing beyond
  (platform::move_across, tested); before, it was held on the iPad's screen and one elsewhere jumped to
  its centre.
- **No reconnect storm without Screen Recording (host and client).** A host without the permission made
  the virtual display for every attempt and only then failed to capture, and the cable dialled again
  at once: the computer's screens rearranged every ~4 s until the iPad was locked by hand. Now the host
  checks first, makes no display and tells the iPad why (NOT_ALLOWED, 0x8E); over the cable it waits for
  the permission, then dials by itself. Any cable session that ends within 10 s is retried after 1, 2, 4…
  up to 30 s (retry.rs, tested). The iPad says what to allow on the computer and does not return there
  on its own for 30 s. `IPD_TEST_NO_CAPTURE=1` pretends the permission is missing. Checked on the device
  (cable: one attempt, then waiting; Wi-Fi: refused without a display).
- **Scrolling and pinch to zoom (client; the scroll phases also on the macOS host).** Two-finger scrolling
  goes out as a trackpad's (SCROLL carries the gesture's phase and the momentum after it; the macOS host
  posts continuous scroll events): Terminal no longer jumps many lines. Fast moves speed up as on a
  trackpad (×1 up to 200 pt/s, ×3 from 1600 pt/s), slow ones stay exact. A finger the screen briefly loses
  and finds again no longer makes the scroll jump up and down. Pinch zooms the iPad's own picture (1:1 to
  4×) at the fingers and pans it while they stay down; the overlays keep their size and a tap lands where
  the finger is at any zoom; a 1:1 button bottom right while zoomed fades 0.3 s after the picture is back.
  Checked on the device.

### 2026-12-20
- **Capture at twice the frame rate, our own pacing (macOS host, R4 027).** Asking ScreenCaptureKit for
  exactly 1/fps dropped frames that came a little early: the busy seconds over Wi-Fi peaked at 58 fps. It
  now asks for 2 × fps and pace.rs lets a frame through when it is due (a quarter period early counts); a
  frame held back is sent by the 50 ms tick if nothing newer comes, so a burst's last change is never lost.
  The logs peak at 60–61 fps since (tested).
- **decode-bench: a long paced run with a verdict (R4 026).** `decode-bench sample.ipds MINUTES` decodes
  at 60 fps for that long and prints per minute the P-frame median and p95, keyframes and the backlog;
  "steady" when every minute's p95 is within 80 % of the period and the backlog does not grow (pure C, tested).
- **UDP that stops mid-session falls back to TCP (host and client).** The host sends a probe once a
  second when nothing else went over UDP; the client gives up on UDP after 3 s without a datagram while TCP
  has flowed without a gap for 2 s (both silent is a Wi-Fi blackout: wait, and TCP's held-up messages after
  one are no sign of a dead path), sends UDP_OFF and tries again in 15 s (tested).
- **UDP uplink from the start, not from the first touch.** The host confirmed INPUT_UDP only on an input
  datagram, so in a session nobody touched everything from the iPad stayed on TCP, and a burst of loss once
  held it back 13 s and ended the session. The client probes (0x25) once a second until INPUT_UDP comes.
- **A pause of the iPad's radio holds video after 2 s and resumes with a recovery frame (host).** 107 of
  112 holds in four hours were the radio pausing for about a second; each resumed with a ~260 KB keyframe.
  Now a frame from a long-term reference the iPad showed (a keyframe only where there is none).
- **A "link 10 s" line from the iPad:** the longest wait for a datagram and the longest time it sent
  nothing over UDP and TCP, to tell a dozing radio from a stalled sender.
- **The host log is one file a day, kept for 30 days (macOS).** The 5 MB rotation into one host.log.1 had
  thrown away 2026-12-17 to 19; host.log points at today's file (logfiles.rs, tested).
- **Rework after the review (branch mac/rework, merged into main).** The review fixes 007–024 made Wi-Fi
  3–5 times worse on the device (silences, lost frames, slow pings) and the iPad drained instead of
  charging, so the client and host went back to the code before them (77c2ed2) and the review's findings
  were fixed again one at a time, each checked on the device. Audio: the iPad's buffer keeps a cushion
  for the waits Wi-Fi makes (the longest of the last two minutes), underruns fade. Host: anything from the
  iPad proves it is there (not only a PONG over TCP); the UDP seq (the nonce) goes on across a session's
  UDP setups, both ways; presses reach the system in order and held buttons are released when a session
  ends (one thread posts pointer input, for every platform); shortcuts are one sequence in common code
  (keys.rs); float audio becomes 16-bit in common code; a Wi-Fi dropout loses datagrams, not the session;
  the writer follows a socket the client set up anew; the display cooldown and the safety net hold after an
  early end, a claim answers busy after 10 s; one capture restart at a time; the identity is never replaced
  and is created 0600, one pairing question at a time, the pairing dialog gives up after 110 s; bitrate
  floor below --bitrate, Level 4.2 fallback, usbmuxd timeout, a NACK cut short ignored; ipd-probe fixed.
  Client: no clicks from the last session; HELLO first; video stays on TCP until the host's first
  datagram, a failing UDP socket falls back; each UDP run cleans up only its own state, a stuck write ends
  the session; the automatic return waits for the user's pick, a failed resolve is retried; the disconnect
  timer, one-shot modifiers (shifted US symbols have their key) and questions behave; a finger lifting
  from three is no swipe; parity datagrams are checked; the key of a character is pure C with a test.
  Not taken over: the frame queue (it dropped frames on Wi-Fi bursts and made the switch to the cable
  slow), gestures in C, one session context, the handshake vectors (they rewrite the handshake for tests),
  the copy savings (load measured: host ~9 %, iPad ~13 % of a core; the savings would not show).

### 2026-12-18
- **Review fixes 007–024**: rolled back on 2026-12-20, see above.

### 2026-12-18 (earlier)
- **UDP: a gap that shows late still gets its NACKs** (to check on the device). First session with the
  parity / whole-frame NACK (03:17–04:20, 63 min, 3.75 Mbit/s on average): 13 lost frames (morning: 153 in
  76 min at 2 Mbit/s), p95 latency 20 ms (45), p99 40 ms (156). Of the 13, 10 had no datagram arrive and
  7 were given up with no NACK at all: the 150 ms wait counted from the last frame shown, and when the
  radio held datagrams back and they came in a bunch the gap showed only ~130 ms in. The wait now counts
  from when the gap showed, for gaps of up to 8 frames; a longer one (a blackout) is given up as before,
  a recovery frame being quicker there (simulated blackouts: picture back 52 ms after the radio, as before).
  Test f5 in client/tests.

### 2026-12-17
- **UDP: no frame lost to a single lost datagram** (to check on the device). The XOR parity (one per 10
  chunks, since the start of UDP media) skipped groups of one chunk — on a still screen (0.5–1 Mbit/s,
  25 fps) nearly every frame — so one lost datagram lost the frame. And a frame none of whose datagrams
  arrived could not be NACKed (the client did not know its size), only given up 150 ms later. Now every
  group has a parity (a copy for one chunk; older clients already repaired that), and a frame missing
  while a newer one arrived is asked for whole (NACK with no chunks, up to 3 times; an older host ignores
  it). The lost-frame line in the host log says what was missing ("no datagram of it arrived" or "k of n
  chunks", NACKs sent) to tell bursts from single losses. Morning 2026-12-17 04:07–05:23 before the change:
  153 frames lost in 76 min. Simulated (client/tests, s3): still screen, 5% random loss — 0 lost.
- **Rejected: Bluetooth as a second link.** AirDrop finds peers over Bluetooth LE and moves data over Wi-Fi
  (AWDL), not both at once. BLE on iOS 10 gives ~100–200 kbit/s (GATT only; L2CAP channels from iOS 11;
  classic Bluetooth is closed to apps) against 0.5–9 Mbit/s of video; Bluetooth shares the radio with
  2.4 GHz Wi-Fi; this iPad's BTServer crashes every 10–20 s while the AirPods Pro are near (seen
  2026-12-17 22:58: six crashes in 100 s; iOS 10 does not know them, `isAppleAudioDevice 0`); and a new
  transport with pairing on every host. A side channel for discovery or "Wi-Fi is gone" would gain little:
  a session is ready in 40–100 ms.
- **Rejected: a direct Wi-Fi link to the Mac.** macOS dropped ad hoc networks (Big Sur); Internet Sharing
  over Wi-Fi needs another uplink (Ethernet) and takes the Mac off the home Wi-Fi, set up by hand, no API;
  AWDL is left alone by decision; the iPad's own hotspot needs a carrier SIM. The gain (each packet crosses
  the air once) comes as well from the Mac on Ethernet to the router, plus the iPad on 5 GHz.

### 2026-12-16
- **"Disconnect" over the cable works** (checked 21:03: redial refused, host left the cable alone; replug / pick brings it back). It never held: the host redialed the cable
  0.3 s later (20:52:08, ended and accepted in the same second). Now the client refuses that one redial
  with BUSY for 3 s after the user ends a cable session; the host leaves the cable alone until it is
  plugged in again or the iPad picks the computer over Wi-Fi. The disconnect timer uses the same path.
- **Disconnect timer** (checked 20:27: alert, session ended, cable answered BUSY, the iPad locked). Menu row "Disconnect timer": off / 15 / 30 min / 1 / 2 h,
  remembered. The period runs from the session start; a touch on the iPad or "Continue" starts it over (a
  low-latency restart does not). When it is up an alert counts down 60 s with "Continue" and "Disconnect";
  at 0 the session ends like "Disconnect" (no automatic return, no knock) and the client answers a cable
  dial with BUSY, so the host leaves the cable alone and the iPad locks after its auto-lock time. Picking
  a computer or coming back from the lock screen lets the cable in again. While the computer sleeps the
  iPad is dark and locks anyway: no alert then. Logic in ios/IPDSleepTimer.c (tests/test_sleep.c).
  First try (20:11–20:24) never fired: each sleep/wake of the computer's screens restarted the session and
  with it the period. Now a reconnect keeps the period; only a touch, "Continue", the menu, a picked
  computer or unlocking the iPad start it over. The overlay shows the time left until the alert (then the alert's
  countdown) top right next to the battery (moved there), and lost its dark background (text with a shadow).
- **Wi-Fi pings back to 10/s during video** (measured: one session 07:11–10:48, silences 7, 2, 0, 0 an hour). After the battery change (03:30, 4/s
  while frames flow) one-second silences rose from ~0–11 to 27, 51, 92, 119 an hour; at 06:55 a PONG came
  back 9.8 s late (packets queued for a dozing radio, not lost). The battery measurement showed no gain
  inside a session, so the radio gets its 10/s again; USB stays at 2/s. Count the silences an hour again.
- **Client: dials with a 4 s limit, one automatic dial at a time** (to check on the device). Found with the new
  log lines (07:00): a 15 s radio blackout ended the Wi-Fi session; the iPad's automatic returns at
  07:00:23, :30 and :36 each hung in connect() (the system's SYN retries) and fired together with a picked
  one when the radio came back at 07:00:40 — the host refused two as "not replacing", the picked one
  replaced the running session; ~40 s without a picture. Same pattern as the slow return after the cable
  pull at 05:44. `ipd_dial` (non-blocking connect + poll, `client/tests/test_dial.c`); while a dial is
  under way automatic returns are skipped, a picked computer always dials.
- **Client: the picture stays while the low-latency switch restarts a session** (checked on the device
  05:53, 8 switches over the cable on the Mac: no empty screen, back in < 1 s). The
  picker was not the flash on the Mac over the cable: the ending session cleared the image
  (`flushAndRemoveImage`) and the stats line, so the screen stayed empty for the 0.2–0.5 s until the computer
  dialed back. A restart now keeps both; cleared only if the session does not return within 3 s.
- **Slow Wi-Fi return after pulling the cable (05:44, to diagnose):** the iPad dialed 2 s after the pull, the
  host started a session but printed no stats for 7 s (its loop blocked on a socket the iPad did not read);
  two extra TCP connections never finished the handshake; the next automatic return 6 s later worked. The
  host did not knock. The iPad's own lines (dial, session start / end and why) went only to NSLog — they now
  reach the host log with the next session, the host logs the peer port to match them. A pull at 05:55:21
  went normally: dial 2 s later (the 1.5 s grace), one connection, picture at 05:55:24. The slow case is
  rare (~1 %); the new lines will show it when it happens again.
- **Linux: the low-latency switch restarts capture instead of ending the session.** A new stream size
  restarts capture on the same display; the host waited for a new virtual monitor, but on Linux the
  monitor lives as long as the display and keeps its name (Meta-0), so it gave up after 3 s and the session
  ended. The kept monitor is reused now: capture in the new size in ~200 ms, the laptop's screens are not
  reconfigured. Tested on Wi-Fi and USB (`still_listed`, test in linux.rs).
- **Client: no picker flash when the switch restarts a cable session** (to build and check on the device).
  On USB the iPad closes its session and the computer dials back ~0.5 s later; meanwhile the picker showed
  for a moment (not on Wi-Fi, where the iPad dials itself). For 3 s after the switch the last picture
  stays; the picker comes only if the session does not return. Open question: the Mac host shows no
  flash — probably it dials back faster (on Linux: the 300 ms usbmuxd poll + ~200 ms capture restart before
  the session counts as connected); not measured.

### 2026-12-15
- **A dead cable session no longer locks the iPad out** (seen 04:42: the USB link stalled, the host kept
  the session for 36 s and refused the iPad's Wi-Fi attempts as "busy" four times): when the reader stops,
  the host closes the link so a writer blocked on it gives up at once (~5 s instead of ~36 s); and the
  iPad on the cable dialing over Wi-Fi replaces its cable session (to the iPad it is dead) — the cable
  takes the session back once it reconnects. Not reproduced on purpose; watch the log.
- **Linux: typing from the iPad works in any layout.** Mutter types a keysym only if the active layout
  has it: with RU active no Latin letter came through, and Cyrillic never did (it was sent as Unicode
  keysyms, the ru layout lists Cyrillic_a…). Cyrillic now goes as the layout's keysyms; before a letter of
  the other script the host switches GNOME's layout the way the user would (Super+Space, steps from the
  MRU list); characters no layout has (emoji, €, é) go through Unicode entry (Ctrl+Shift+U, hex, Space —
  GTK and IBus). Tested on the iPad: English, Russian and emoji in the text editor and the browser.
  The host logs the first keyboard input of a session (never what was typed).
- **Safety net: no stale Bonjour records.** The host's shared mdns-sd daemon answered from its cache:
  right after the user tapped Disconnect it still saw the iPad "at" another computer and dropped the
  safety net. Each look now uses a fresh daemon. Tested: Disconnect → no knock.
- **Linux: clean exit on SIGTERM during a session** (was SIGSEGV: the NVIDIA driver's exit handlers ran
  under threads still encoding). The host exits with `_exit` after the Bonjour goodbye, and unmutes the
  computer first if it had muted it.
- **Keyboard bar for every computer:** framed keys with gaps between them (arrows were easy to miss);
  modifiers by position — ctrl, ⊞ (⌥), alt (⌘) — sent as "second / third key" and turned into the host's
  own keys (Win/Super and Alt on Windows and Linux, ⌥ and ⌘ on a Mac). Shortcuts follow the key position:
  copy is alt (⌘)+C on a Mac, ctrl+C on a PC. Tested on the Mac.
- **Linux: NVENC on NVIDIA** — capture + encode 12–14 ms → 6.7 ms (p95 7.4–9 ms), measured with
  `ipd-probe` over loopback at 60 fps. The Radeon 680M's VA-API encoder alone took ~9 ms a frame at
  1664×1248; NVENC takes ~2.5 ms. The frame goes `glupload → glcolorconvert → glcolorscale` (OpenGL on
  the NVIDIA card, where GNOME renders too) into `nvh264enc` (p1, ultra-low-latency, no B-frames).
  Bitrate changes apply in place (no keyframe). Order: NVENC, VA-API, x264; `IPD_ENCODER=nv|va|x264`
  overrides; if NVENC fails the host switches to VA-API for the rest of its run. Tested on the iPad over USB:
  latency 8.5–10 ms (was ~15 ms), sharp picture, no artifacts.
- **Safety net for reconnects** (host on macOS and Linux; Windows: stub): when a Wi-Fi session ends without
  the iPad leaving for another computer and the iPad does not come back by itself, the host knocks on it.
  It knocks only on an iPad that has announced `auto=1` (free, not disconnected by its user, not
  connecting to a computer the user picked) for 8 s in a row — an iPad that just came back (unlocked,
  app reopened) returns by itself first — at most every 15 s, for up to 10 minutes; it stops when the
  iPad declines or shows another computer. iPads are found through `platform::find_ipads`: macOS uses
  the system's Bonjour (dns_sd), Linux mdns-sd. Tested on the Mac: Wi-Fi off and on, lock and unlock —
  the iPad came back by itself every time and the host did not knock (the knock itself not seen yet).
- **WindowServer crash on reconnect** (macOS 26, 2026-12-15 03:15): the iPad returned right as its kept
  display expired, the host created a new display while macOS was still restoring the configuration,
  and WindowServer hit an assert creating a menu-bar surface (the same assert as 2026-12-12 16:48). A new
  virtual display now waits until 3 s have passed since the last one was removed. The iPad also started
  two automatic returns at once (its retry timer and Bonjour each started one); now one at a time.
- **The iPad sleeps with the computer** (macOS): when the Mac's screens sleep (idle, Sleep) or the Mac goes
  to sleep, the host sends SLEEP; the iPad goes black at minimum brightness and may auto-lock. The first
  touch wakes the Mac's screens (WAKE → `IOPMAssertionDeclareUserActivity`) instead of clicking; waking the
  Mac from its own keyboard lights the iPad up. The lock-screen password can be typed from the iPad.
  Tested over USB and Wi-Fi. Fixed after the first test: a fallback timer from an earlier dark spell lit
  the iPad up during the next one (frozen picture over Wi-Fi). Other platforms: no-op stubs for now.
- **"Show on iPad" in the Mac menu:** iPads found over Bonjour (`_ipad-display._tcp`) with their state from
  the iPad's TXT record — connected to this Mac / connected to “…” / free, and “new” when not paired. A click
  knocks on that iPad (the iPad asks if it shows another computer); the menu shows “Knocking on…”, “… stayed
  with another computer” or “… did not answer”. The iPad now announces its key id and the computer it is
  connected to (`id`, `at`, `atn`) and updates them on every connect and disconnect.
- **The cable no longer pulls the iPad back:** when the user moves the iPad to another computer (picked in its
  menu or a knock accepted), it sends LEAVING to the old host; a host on the cable then leaves it alone until
  the cable is plugged in again (as after “Charge only”). The cable question comes only on a new connection.
  Picking this computer again on the iPad (or a knock from it) makes the host try the cable again, so the
  session moves from Wi-Fi back to the cable (before, it stayed on Wi-Fi with the cable plugged in).
- **Switching on a knock:** a computer that connects to the iPad over Wi-Fi while it shows another one
  gets a question on the iPad (“… wants to show its screen here” — Switch / Stay, 30 s, then stays).
  Staying answers BUSY and the knocking host stops (it used to retry every second). An
  automatic return or the same computer never replaces a session. Host side: `--target tcp:<ipad>:47800`.
- **Lid closed (iPad as the only screen):** while the lid is closed the host keeps the virtual display
  even when the iPad disconnects or locks; removing it would put the Mac to sleep. Tested: lock the iPad,
  unlock, the picture returns and the Mac stays awake.
- **Linux: sleep with the computer, wake from the iPad.** The host reports blanked screens (Mutter
  `PowerSaveMode`, the screen shield) and a suspend (logind) as SLEEP; WAKE lifts the blank like a key press;
  the lid state comes from logind. Tested: the iPad went dark with the laptop and a touch woke its screens.
- **Linux: a locked screen no longer ends sessions in a loop.** GNOME refuses new screencast sessions while
  locked ("Session creation inhibited"); the session now keeps the link, tells the iPad to go dark and
  retries every second until the screen is unlocked. When GNOME closes the session on lock, the host
  first tells the iPad to go dark, then ends it (the iPad used to flash its picker). Tested over USB and
  Wi-Fi: the iPad goes dark at once and the picture returns after unlocking.
- **One host per user session** (lock file in `$XDG_RUNTIME_DIR`). Two hosts at once meant two virtual
  displays: on a laptop whose panel runs on NVIDIA, a second 2560×1920 display appearing while the first
  went away ran out of video memory and crashed GNOME Shell (seen once, with a test host knocking beside
  the main one).
- **Linux host (GNOME on Wayland)** — `host/src/platform/linux.rs`, no root, no portal dialogs:
  - virtual monitor through Mutter's own D-Bus API (`ScreenCast.RecordVirtual`, a real monitor of the
    desktop), input through `RemoteDesktop` (absolute pointer, buttons, scroll, keycodes and keysyms);
  - capture straight from PipeWire (`linux_pw.c`): frames plus the cursor as metadata, blended in by the
    host — the real cursor (shape changes, the laptop's own mouse) and 60 fps when only the cursor moves
    (Mutter's embedded cursor sends nothing then, and `pipewiresrc` drops cursor-only buffers);
  - GStreamer for encoding only: `appsrc → vapostproc → vah264enc` (VA-API, AMD/Intel), x264 fallback
    (`IPD_ENCODER=x264`); GStreamer is called through a small FFI (`gst.rs`) linked against the
    runtime `.so.0` files; PipeWire needs `libpipewire-0.3-dev` to build;
  - HiDPI: the monitor runs at scale 2 (1024×768 pt = 2048×1536 px, like the Mac); with GNOME's text
    scaling above 1 the default size grows by it (1.25 → 1280×960 pt) so apps get the same room;
  - monitor layout kept: Mutter treats each virtual monitor as a new setup and resets every screen to its
    defaults, so the host applies a temporary config that restores the other monitors as they were;
  - after any monitor reconfiguration the PipeWire consumer reconnects (Mutter otherwise drops to a few fps);
  - screen lock: GNOME closes the remote-desktop session; the host notices, ends the session and creates a
    new display when the iPad comes back (dead pipelines are no longer reused);
  - system audio: the default sink's monitor through PipeWire, the computer muted with `wpctl`;
  - three-finger swipes map to GNOME: ←/→ workspaces (Super+PageUp/PageDown), ↑ overview, ↓ app grid.
  Measured on a Ryzen laptop (Radeon 680M) over a local loopback client: 58–60 fps, 12–14 ms
  capture → sent, 0.1–0.2 Mbit/s for a moving cursor on a still screen; the iPad over 5 GHz Wi-Fi 13–26 ms.
- **VA-API bitrate changes** restart the encoder's sequence (a full keyframe): small changes now wait for a
  keyframe that is sent anyway; only a sharp drop (40%+) goes through at once, at most every 3 s. Before,
  each Wi-Fi back-off produced a keyframe that caused the next back-off (37 changes in one session).
- **Bonjour withdrawal on exit** (mdns-sd hosts): SIGINT/SIGTERM unregister the service first, so the iPad
  does not list a computer that is gone.
- **`ipd-probe`** (`host/src/bin`): a test client written from PROTOCOL.md that plays the iPad's part —
  pairing, HELLO, TCP/UDP media, input — and prints the stats; `--out` saves the video as Annex B.
- **iPad client** (to build and test on a Mac):
  - the computer of the running session is marked **Connected** in the picker (was "Paired");
  - fixed: after the app went to the background and came back, the iPad stayed on a black screen and did
    not return to the computer. The session ended while in the background, where the client reports no
    status, so the picker still believed it was connected and the automatic return never fired.

### 2026-12-14
- **macOS host as a menu-bar app:** `host/macos/make-app.sh --install` builds *iPad Display Host.app* (icon,
  `LSUIElement`, signed). Screen Recording, System Audio Recording and Accessibility belong to the app, not the
  terminal; it asks for the first two on launch. Menu: status (`Connected: iPad Legion · Wi-Fi`), grant
  permissions, open log, open at login (`SMAppService`), quit. Pairing is confirmed in a dialog; the log goes to
  `~/Library/Logs/ipad-display/host.log`. The same binary still runs as the CLI host from a terminal.
  Signed with a self-signed certificate (`SIGN_ID`) the permissions survive rebuilds; ad hoc they do not.
- Wi-Fi on 5 GHz, measured: average latency 6–20 ms, p95 20–35 ms, one lost frame per minute (2.4 GHz: ~36 ms).
- **Install over SSH:** `make install-ssh` in `client/` copies the IPA to a jailbroken iPad and installs it
  with `appinst` (key login; set `IPAD_SSH` to the device, `IPAD_PORT` defaults to 22). Works over Wi-Fi.

### 2026-12-12
- **Long press holds the left button** (until the finger lifts; moving drags) for apps that act while the
  button is held; right click stays on the two-finger tap. Fast double taps read as two touches are
  now a double click instead of a right click.
- **Three-finger swipes** like the Mac trackpad: left/right switch desktops and full-screen apps
  (Ctrl+→/←), up opens Mission Control (Ctrl+↑), down App Exposé (Ctrl+↓). Two fixes were needed: shortcuts
  press the modifier keys for real (flag-only Control stuck and turned taps into right clicks), and
  arrow/F keys carry the Fn and keypad flags hardware keys have (without them macOS ignores Ctrl+arrow).
- Fixed: after closing and opening the lid touches landed on the Mac's own screen — CGDisplayBounds in the
  host kept the arrangement from when the iPad display was main. The display's position now comes from
  ScreenCaptureKit once a second.
- **Packet pacing over Wi-Fi:** frames larger than 16 datagrams go out in bursts of 8 at ~4× the target
  bitrate (≥ 40 Mbit/s) instead of one burst; sending happens outside the lock so audio is not delayed.
- **Faster first connection:** cable polled every 0.3 s; the iPad returns to its last computer after 1.5 s
  and retries every 3 s. Cold start over the cable, measured: app launch → picture 2.6 s (port 0.44 s,
  host connects 0.14 s later, display 0.57 s, capture start 1.8 s). Timings logged on both sides.
- **No more 10 s display setups:** setting the HiDPI mode (CGCompleteDisplayConfiguration, permanent)
  sometimes blocks for exactly 10 s. macOS restores the remembered mode by itself after ~1.5 s, so the
  host now waits up to 2.5 s for that and configures only if it does not happen.
- Wi-Fi with pacing: RTT 117 → 12 ms, average latency 69 → 36 ms, lost frames 10 → 1 per ~2 min.
- **On-screen keyboard:** the iOS keyboard types into the computer (menu → Keyboard). Text goes as
  characters (any layout, emoji); a bar adds Esc, Tab, one-shot Ctrl/⌥/⌘ and arrows; shortcuts map by key
  position (⌘ + «с» = ⌘C). The picture slides up so the spot last clicked stays above the keyboard.
- **Capture watchdog:** if the cursor moves on the display but ScreenCaptureKit reports no change for 2 s,
  capture restarts. Diagnostics in the log when frames stop (idle/other statuses, encoder in flight).
- Connection setup timing in the log (host side ≈ 2 s on a cold start: display 0.5 s, capture 1.5 s).
- **UDP media over Wi-Fi:** video and audio as encrypted datagrams, one XOR parity per 10 chunks, NACKs
  for the rest, frames dropped after 150 ms instead of stalling the stream; falls back to TCP if no UDP
  arrives. Measured: ~20 ms average, p95 30–50 ms, no multi-second stalls (TCP: stalls up to 2 s).
- **Rate control per link:** Wi-Fi is capped at 12 Mbit/s (`--wifi-bitrate`; more fills the iPad's radio
  and latency climbs), backs off −20% at p95 > 100 ms and climbs +20% per calm second (p95 < 50 ms).
  Silence counts as congestion: fewer than half the frames confirmed or no PONG for 1 s backs off
  (before, missing acks looked "calm" and the rate grew until the session timed out). Resent UDP chunks
  are not a congestion signal (Wi-Fi loses packets at random; FEC/NACK repair that).
- UDP fallback clock starts at the host's UDP_READY (capture setup used to trip it); a session that fell
  back to TCP offers UDP again every 15 s.
- **Capture restart:** if ScreenCaptureKit stops (display briefly reconfigured), capture restarts on the
  same display and sends a fresh keyframe.
- **Automatic return** to the last computer (remembered from any session, USB included) every 5 s while
  disconnected, unless the user tapped "Disconnect".
- Stats line shows link and transport: `USB · TCP`, `Wi-Fi · UDP`, `Wi-Fi · TCP`.
- **Automatic USB / Wi-Fi** (host `--target auto`, the default): USB whenever the cable is in; the iPad can
  connect over Wi-Fi from its menu. Plugging the cable into the same computer switches over silently;
  a device reconnecting replaces its own previous session.
- **Host picker on the iPad:** computers found over Bonjour (`_ipd-host._tcp`), marked paired / new;
  automatic return to the last computer; three-finger hold opens it during a session, with "Disconnect".
- **Virtual display only while needed:** created once a client is accepted; the whole capture pipeline
  (display, capture, encoder) is kept 10 s after a session, so reconnects take 1–2 s and re-send the last
  image as a keyframe (a fresh capture of a static screen delivers nothing). The host waits until macOS
  has really applied the HiDPI mode.
- Fixed a USB/Wi-Fi ping-pong: Wi-Fi never replaces a USB session; the iPad returns to its last computer
  only after 3 s without a session and never replaces a running one unless the user picks a computer.
- **Connection type** (USB / Wi-Fi) at the start of the stats line.
- Fixed: announcing the host's own name over mDNS made macOS rename the computer (`…-2`); the host now
  registers only the service through the system responder.

### 2026-12-11
- **Wi-Fi tuning.** Adaptive bitrate (back off 30% on dropped frames or p95 > 80 ms, creep back +15% after
  2 calm seconds, floor 2 Mbit/s); pings every 100 ms so the iPad radio does not doze; the audio jitter
  buffer grows 10 ms per underrun (up to 200 ms) and shrinks back after 10 s without one.
- **Pairing and encryption** for network connections: X25519 + XChaCha20-Poly1305 + BLAKE2b (Monocypher),
  six-digit code with commit/reveal, both sides remember each other. USB stays in the clear.
- **System audio** to the iPad via a Core Audio process tap (macOS 14.2+), 48 kHz PCM, 30 ms jitter buffer;
  three-finger tap toggles iPad / computer. A "both at once" mode was tried and dropped: the iPad lags by
  tens of milliseconds, which sounds like a strong echo.
- **Localization:** the app follows the system language (English, Russian); host output and docs in English.
- **Public repository** with a short README and MIT licence.
- **Screen lock:** the app closes its socket in the background and reopens it on return, so the host reconnects.
- **Resolution:** default stream 1664×1248 — the largest 4:3 size within H.264 level 4.2, the A6X decoder's
  limit (native 2048×1536 silently goes black).
- **Touch → mouse:** tap, double tap, drag, long press / two-finger tap = right click, two-finger scroll
  with inertia. The cursor is warped to the finger before every event.
- **HiDPI watchdog:** macOS sometimes reverts the virtual display to 2048×1536 without HiDPI; the host
  stores the mode permanently and restores it.

### 2026-12-10
- **Prototype:** macOS host (CGVirtualDisplay, ScreenCaptureKit, VideoToolbox) streaming over usbmuxd to an
  iOS 10 client (AVSampleBufferDisplayLayer); 3–9 ms latency over USB.
- **Jailbreak:** iPad 4 on iOS 10.3.4 with socket + AppSync Unified (h3lix RC6 failed at `uicache`).

## Notes from the backlog (archived 2026-12-20)

The backlog's list of next steps and its known issues as they stood on 2026-12-20, before it was
shortened: the measurements and the reasons behind done items are kept here.

### Next steps as of 2026-12-20

- **From the 2026-12-18 review, left for later.** macOS: checkMode/selectMode run on the main queue and
  block it (and the menu) for ~1.8 s each time a display is created — move off the main queue after
  checking which calls need it. Three-finger swipes (Ctrl+arrows) sometimes switch the desktops of the
  main display or of both, though the cursor is on the iPad's: macOS picks the display by focus, not by
  the cursor (host log 2026-12-20 02:02: one Ctrl+arrow per swipe, right flags, cursor on the iPad's
  display); a fix would need macOS's private call that switches a given display's space. Client: UDP that stops mid-session (after the first datagrams) is noticed only by the reassembly
  watchdog — fall back to TCP after N seconds of silence. Linux adapter (developer's code): lock order of
  `cur`/`applied` in Capture (deadlock on a bitrate change during a rebuild), appsrc `leaky-type=upstream`
  drops the new frame, fps not capped by the client's max_fps, `failed` not atomic in linux_pw.c, bounds
  of cursor/frame metadata, `then_some` unref of NULL in gst.rs, no recovery after a VA-API/x264 error,
  RemoteDesktop session left running on a create_display error, gsettings run per keystroke and a
  blocking D-Bus call per pointer move, PrepareForSleep polled, mute restored on another device, a new
  monitor dropped when the scale is restored, fixed GstBuffer offsets (64-bit only); `Stream::release_input`
  needs its Linux implementation (Input::release_all).

1. ~~**"Switch / Charge only"**~~ tested 2026-12-15 (Mac + Linux).
2. ~~**Host-initiated connection and switching**~~ done 2026-12-15 (knock, question on the iPad, "Show on
   iPad" in the Mac menu). Safety net for reconnects done (macOS, Linux; Windows to do).
3. ~~**Low-latency Wi-Fi transport.**~~ done 2026-12-12 (UDP). Still possible: UDP with FEC and NACK, late frames dropped instead of retransmitted,
   intra-refresh instead of large keyframes. TCP turns a 1–2 s Wi-Fi blip into a multi-second stall.
4. ~~**On-screen keyboard**~~ done 2026-12-12.
5. ~~**macOS host as an app.**~~ done 2026-12-14.
6. **Windows host** (IddCx virtual display, DXGI Desktop Duplication, Media Foundation, SendInput,
   WASAPI loopback). Required.
7. ~~**Linux host**~~ done 2026-12-15 for GNOME on Wayland. Other compositors (KDE, wlroots) would need
   their own virtual-output and input paths.

8. **Linux capture latency.** ~~12–13 ms~~ 6.7 ms with NVENC (2026-12-15). Left: the frame is still copied
   through the CPU (PipeWire SHM → our buffer → OpenGL); DMA-BUF frames from PipeWire imported into OpenGL,
   with the cursor drawn there, would save the copies (~3 ms). Laptops without NVIDIA still use VA-API.

9. **Battery life: frequent polling.** Every periodic wake-up costs battery on both sides; check each one,
   measure (Energy Impact on the Mac, battery drain on the iPad over an hour), then slow down or make
   event-driven what does not need to be frequent. Inventory (2026-12-15):
   - *iPad:* the screen never sleeps while the app is open (`idleTimerDisabled` stays on even with no
     session, e.g. sitting in the computer list); PONG for every ping (10/s); the Wi-Fi radio is kept awake
     on purpose by those pings; automatic-return timer every 3 s even while connected; continuous Bonjour
     browsing in the computer list; FRAME_SHOWN for every frame.
   - *Mac host, always:* usbmuxd device list every 300 ms even with no iPad (a notification from usbmuxd —
     `Listen` — would replace it); expire loop every 1 s.
   - *Mac host, per session:* writer loop wakes every 20 ms; pings and the sleep check 10/s each; audio
     loop 100 ms; capture tick timer every 50 ms (`IPDStream tick`, also while the display lingers);
     HiDPI mode check every 1 s while a virtual display exists.
   - *Safety net:* a Bonjour look (2–3 s) every 4 s for up to 10 minutes after a lost Wi-Fi session.
   **Done 2026-12-16 (to measure on the device):** the iPad's screen may sleep when no session runs
   (auto-lock; during a session it stays on, as before); the 3 s return timer runs only while
   disconnected; Bonjour browsing only while the panel is on screen; pings (10.3): over USB twice a
   second, over Wi-Fi 10/s only on a still screen (the radio must not doze) and 4/s while frames or
   audio flow. Measured before: the host idles at ~0.1 % CPU and ~1–1.5 wake-ups/s (the 300 ms usbmuxd
   poll is not worth changing); in a USB session ~6 % CPU, 12–18 wake-ups/s. The iPad on battery with
   the panel showing and no session: 580–680 mA (the screen); FRAME_SHOWN per frame stays (latency and
   long-term references need it).
   **Measured 2026-12-16** (Wi-Fi session on battery, brightness 19 %, 3 min each, similar content):
   before ~725–735 mA, after ~765 mA (with 35 fps instead of 27) — no gain inside a session within the
   noise: the screen, the radio (kept awake on purpose) and the decoder dominate. The real saving is
   outside sessions: the screen now sleeps instead of drawing 580–680 mA. Closed.
   Ideas: let the iPad screen sleep when no session runs; pings every 250–500 ms on USB (only Wi-Fi needs
   them to keep the radio up) and an adaptive rate on Wi-Fi; event-driven USB detection; stop the 3 s timer
   while connected; FRAME_SHOWN batched or every Nth frame.

10. **Bottlenecks between host and client** (measured 2026-12-15, seconds with ≥ 20 fps: USB 48 min,
    Wi-Fi 51 min). USB: latency median 8.7 ms (90%: 10.3), p95 17 ms, capture + encode 6.1 ms, RTT 1.9 ms,
    28 lost frames. Wi-Fi: 16.4 ms (90%: 30.4), p95 55 ms, capture + encode 5.8 ms, RTT 5.4 ms (90%: 30),
    544 lost frames (one per ~6 s); video median 2.5 Mbit/s. In order:
    1. *Measure what is not measured* — probably the largest share of real latency: the wait for the Mac's
       compositor before capture and for the iPad's refresh after decode (up to 16.7 ms each at 60 Hz), the
       iPad 4's decode time (decode with VTDecompressionSession to time it), touch → photon.
       **Decode measured 2026-12-16** (`host/macos/stream-sample.sh` → `client/tools/decode_bench.m` on the
       iPad over SSH, 10 s of a synthetic desktop encoded like the host): the A6X takes **14.2 ms per P-frame
       at 1664×1248** (p95 15, even for 4 KB frames), **30–35 ms per keyframe** (260 KB). By size: 1280×960
       10.5 ms, 1024×768 8.5 ms (P-frames of 15 KB); 2048×1536 is refused (-12910, level 4.2). Roughly
       5 ms + 4.4 ms per megapixel + a little per KB. The same stream on the Mac: 2–3 ms. So the iPad's
       decode (plus the wait for its next refresh, ~8 ms on average) is a larger share than capture + encode
       (6 ms). Touch → frame handed to the iPad's display is logged as "to shown" (client clock).
       **Measured 2026-12-16 02:33–02:35** (seconds with ≥ 20 moves, medians): USB — uplink +1 ms, move →
       capture **15 ms**, capture → shown 6.9 ms (encode 4.8), to shown 21 ms; Wi-Fi — move → capture 6.9 ms,
       capture → shown 14.6 ms, to shown 19 ms, but uplink p95 +87 ms (moves bunched by the radio). With
       decode (14 ms) and the wait for the refresh (~8 ms): **touch → photon ≈ 43 ms on USB**, plus the touch
       scan and the panel. Odd: move → capture is 15 ms on USB in every second (56–58 fps) but 3–7 ms on
       Wi-Fi after the first seconds (16–18 ms at its start) — the largest part the host controls; find out
       why (SCK queue / frame pacing at a steady 60 fps? the TCP POINTER path?) before 10.2.
       Decided 2026-12-16: USB is smooth enough, not worth it; latency on other hosts is judged by
       measurements there.
       **Low-latency switch** (2026-12-16, to check on the device): a speedometer icon in the iPad's panel
       asks for a stream of at most 1280×960 (HELLO flags bit 3; ~4 ms less decode per frame, keyframes
       33 → 16 ms, a softer picture). Remembered on the iPad; a change restarts the session with the same
       computer (Wi-Fi: the iPad dials again; USB: the computer dials back).
    2. *USB: capture + encode is ~70% of the measured latency* (6 of 8.7 ms; transfer 1–2 ms). Capture at
       the stream size (1664×1248) instead of scaling from 2048×1536; slice encoding so the transfer starts
       before the frame is done; large frames (keyframes, full-screen changes) make the 17 ms tail.
    3. *Wi-Fi: the iPad 4 radio (802.11n, one antenna)* makes the tail. Free air time: **audio is
       uncompressed PCM, a constant 1.5 Mbit/s — about 40% of the Wi-Fi traffic** at the median video rate;
       ~~AAC-ELD or Opus would need 64–128 kbit/s~~ Opus since 2026-12-15 (libopus vendored for every host
       and the iPad, 10 ms packets, ~96 kbit/s; PCM stays for older clients). Intra-refresh instead of keyframes (no bursts). Fewer pings
       if the radio stays awake anyway (see 9).
    4. ~~*Input over Wi-Fi rides TCP*~~ measured and moved to UDP 2026-12-15 (to check on the device): with a
       finger moving, half the seconds had a pause of 100–480 ms between moves (uplink p95 +70 ms median,
       +227 ms at the 90th percentile) while the Mac needed 9 ms from a move to a frame showing it. Moves,
       frame acknowledgements and NACKs now go over UDP; presses over both, numbered (PROTOCOL.md, UDP input).
       The touch measurement stays in the host log ("touch … moves, gap max …").
       After the move (22:19–22:21) moves still arrived in bunches ~100 ms apart (uplink p95 +76 ms). Not
       ours: plain ping from the Mac to the **router** showed the same 40–90 ms spikes every ~0.5 s (to the
       iPad 40–145 ms) with awdl0 active — the Mac's own radio leaves the channel. See 11 (AWDL, by decision
       left alone); a Mac on Ethernet, or USB, avoids it.
    5. *A6X decoder limit (H.264 level 4.2)*: not latency, but sharpness — 1664×1248 stretched to 2048×1536.

11. **Wi-Fi drop-outs and stalls: shorten them, do not fight them** (logs 2026-12-15 04:45–07:07).
    Findings:
    - Session ends: a cable pulled (normal); 05:31:50 the iPad went silent both ways for 15 s at
      12 Mbit/s and 59 fps (radio blackout, session timed out); 05:33:22 and ~07:01:30 the iPad closed the
      socket after a second or two in the background (`display layer failed: Operation Interrupted` on
      return).
    - 07:02:34–07:03:25: 137 lost frames and 12 one-second resyncs **at 2 Mbit/s with RTT 4–10 ms** — not
      a lack of bandwidth but bursts of total loss (0.5–1 s) that FEC and the 3 NACKs (all within ~100 ms)
      cannot repair. Earlier session: 149 lost frames, 14 resyncs in 46 min, 90% of the time at the
      10–12 Mbit/s cap.
    - Environment: the Mac is on Wi-Fi too (each packet crosses the air twice: Mac → router → iPad); AWDL
      is active (channel hopping for AirDrop / Universal Control — left as it is, by decision); another
      network shares channel 36. Not ours to fix, but our code makes each burst look much longer:
    In order:
    0. *Found while writing the tests:* waiting for a keyframe, the client sent a request for **every** P-frame
       that arrived (60/s): the host made frame after frame a keyframe and counted every request as a lost
       frame — part of why the rate fell to 2 Mbit/s. Also two heap overflows in the reassembly (one frame
       with contradicting headers). Fixed with 1–2 (2026-12-15, `client/tests`, `make -C client test`).
    1. ~~*Client: no chain of waits after a loss.*~~ done 2026-12-15 (to check on the device). While it waits for a keyframe it still waits 150 ms for
       each following incomplete frame in turn (6 frames ≈ 0.9 s, then the 1 s watchdog) — the one-second
       freezes in the log. On a loss drop all incomplete non-key frames at once and wait only for a
       keyframe. Small, the largest gain.
    2. ~~*Client: more patience for keyframes.*~~ done 2026-12-15 (to check on the device). They get the same 150 ms and 3 NACKs as a small frame while
       being tens of times larger, so they fall into a burst most often and the cycle starts over. Wait
       ~400–500 ms and NACK more while a keyframe is the newest frame.
    3. ~~*Host: rate control mistakes a radio burst for congestion.*~~ done 2026-12-15 (to check on the device):
       on Wi-Fi congestion is a rising RTT (window median vs. the lowest of the last 30 s), a host queue
       overflow or silence; lost frames with a low RTT hold the rate (a mild cut if they go on, not below half
       the cap). Also seen 17:42–17:44: at 2 Mbit/s repairs kept p95 at 50–100 ms, which never counted as calm. Every keyframe request counts as a
       drop; the rate fell to 2 Mbit/s for 40+ s and the losses went on (only a blurry picture). Tell them
       apart: bursty loss with a low RTT → keep the rate (or a mild cut, quick recovery).
    4. ~~*Host: no video into silence.*~~ done 2026-12-15 (to check on the device): after 1 s without a PONG
       the host holds video (pings go on), the first PONG resumes it with a keyframe; no frames, so rate
       control does not cut the bitrate for the blackout. During the 15 s blackout it sent 58 fps. After ~1 s without a PONG
       send only pings; on the first PONG send a keyframe.
    5. ~~*Client: a short trip to the background ends the session.*~~ done 2026-12-15 (to check on the device):
       a background task keeps the session for 30 s (video and audio dropped, pings answered, no keyframe
       requests); on return a keyframe is asked for and the dark screen comes back if the computer sleeps.
       Meanwhile the host sees no FRAME_SHOWN and backs off to 2 Mbit/s (climbs back in ~10 s; see 4). Keep the socket for a few seconds with
       `beginBackgroundTask` (no video while in the background); a glance at another app no longer
       reconnects.
    6. ~~*The 12 Mbit/s Wi-Fi cap may be too high for the iPad 4*~~ cap lowered to 8 Mbit/s 2026-12-15
       (`--wifi-bitrate` sets it; to compare on the device: lost frames, p95, picture). — try 8 Mbit/s and compare, but only after
       1–3: they may change the picture a lot.
    7. ~~*Each loss costs a whole keyframe*~~ done 2026-12-15 for macOS with long-term references (VideoToolbox
       has no intra-refresh): after a loss the host sends a small recovery P-frame from a reference the
       iPad has shown (PROTOCOL.md, Recovery frames). To check on the device: that the A6X decoder takes
       them (otherwise the display layer fails and the client falls back to a keyframe). Was: (a burst that causes more loss) — intra-refresh / slices, see 10.3.
       Seen working on the iPad 2026-12-15 (21 losses in 37 min, no display-layer failure).
       **Other hosts (decided 2026-12-16):** each platform's hardware encoder (VideoToolbox, NVENC / VA-API,
       Media Foundation) with the recovery frames of the common protocol (LTR where the encoder has it,
       otherwise a keyframe); not a single software encoder for all. OpenH264 only as a fallback where no
       hardware encoder works.

12. ~~**Sound switch in the desktop app.**~~ done 2026-12-15 for the macOS menu ("Sound on iPad" / "Sound on
    This Computer", also between sessions); Linux and Windows when they get a menu. Where the sound plays (iPad / computer) can only be changed on
    the iPad today (C2H AUDIO_MODE). Add it to the host's menu (macOS menu bar; Linux and Windows when they
    get one) for the running session: the host applies the mode and sends H2C AUDIO_STATE (exists: today
    the reply to AUDIO_MODE), so the iPad's switch shows the same state.

### Known issues as of 2026-12-20
- **Linux: fullscreen apps (XWayland games, Steam/Proton) can break when the iPad connects.** Measured
  2026-12-16: on the virtual monitor's hotplug Mutter applies its defaults — the laptop panel goes to its
  preferred 60 Hz and scale 1.333 — and ~1.3 s later the host restores 165 Hz / 1.0: two mode and scale
  changes in a row. A stored layout cannot match: the virtual monitor's serial is a counter (0x23, 0x24…)
  and cannot be set; monitors.xml is read only at login. Keeping the monitor for the host's lifetime was
  rejected (an empty screen nobody can reach). Workaround: windowed mode or minimize before connecting.
  Switching the stream size or reconnecting within the linger time does not reconfigure.
- Frozen picture after the Mac's screens slept (idle dimming): ScreenCaptureKit stops with "no displays
  to capture" and does not list the virtual display while asleep; the restart gave up after 3 s. It now
  keeps waiting (once a second) and resumes when the screens wake. To confirm on the device.
- 2026-12-12 16:48: WindowServer crashed (assert creating a menu-bar IOSurface) right after the host
  re-set the HiDPI mode on a virtual display that briefly reported 1×1 during a reconnect. The mode
  watchdog now ignores tiny transient sizes, acts only on a wrong mode that lasts 2 s, at most every 5 s,
  and the remembered mode must hold 300 ms before it is trusted. Watch for a recurrence. The same assert
  hit again on 2026-12-15 when a display was created right after one was removed (see Done).
- The iPad 4's Wi-Fi drops out for several seconds at a time (seen: 7 s with almost nothing received).
  Wi-Fi sessions now survive 15 s of silence and the iPad resyncs video by itself afterwards.
  Cause found for one case: Bluetooth headphones on the iPad share the 2.4 GHz radio with Wi-Fi; under
  the video stream both dropped out. On a 5 GHz network both work (measured 2026-12-14: ~10 ms average).
- The iOS 10 keyboard covers about half the screen; the split / undocked keyboard (hold the hide key) is smaller.
- Wi-Fi → cable switch shows a short hitch (new session waits for a keyframe); could keep both links until the first USB frame.
- Over Wi-Fi the iPad's first connection after a pause can take a few seconds (display creation + capture start).
- The mdns-sd Bonjour path works on Linux; not yet built on Windows.
- Linux: the virtual monitor's connector serial changes every session, so GNOME never remembers its
  settings; the host restores the layout itself (temporary config). Window positions on the iPad's monitor
  are not restored after a reconnect (decided: not worth a GNOME Shell extension).
- Linux: GNOME's UI font (11 pt at 96 dpi ≈ 14.7 px) is larger than macOS's 13 px, so app chrome looks
  bigger on the iPad than from a Mac; web content is the same size. GNOME has no per-monitor font size —
  use `--display` for the iPad's size, or a 10 pt interface font (`gsettings set
  org.gnome.desktop.interface font-name 'Ubuntu Sans 10'`).
- Linux: a slight cursor lag on fast moves (frames are paced to the frame time); acceptable for now.
- Linux: the first large keyframe over Wi-Fi sometimes needs a UDP resync (2–5 s) right after connecting.
- Wi-Fi: occasional 1–2 s stalls when the iPad radio drops out (seen with RTT jumping to 100+ ms).
- Sharp full-screen changes can spike latency to 50–60 ms even over USB (large frames).
- `CGVirtualDisplay` is a private macOS API and may break in future macOS versions.
