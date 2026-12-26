# ShowMyScreen

Use an old iPad as a low-latency USB second monitor.

**Stack:** Rust host with per-OS adapters (macOS: `CGVirtualDisplay` + ScreenCaptureKit + VideoToolbox H.264 + CGEvent + Core Audio tap),
transport over usbmuxd, Objective-C client for iOS 9.3 and 10 (`AVSampleBufferDisplayLayer`, RemoteIO).
Host status: macOS ✅ · Linux (GNOME on Wayland) ✅ · Windows 11 ✅ (new in 0.3.1).

## Supported iPads

| iPad | System | Stream |
|---|---|---|
| **iPad 4** (A6X) | iOS 10.3.x | 1664×1248 @ 60 fps |
| **iPad 3** (A5X) \* | iOS 9.3.x | 1152×864 @ 60 fps |
| **iPad 2**, **iPad mini** (A5) \* | iOS 9.3.x | 1024×768 @ 60 fps |

\* Support is added, but it has not been tried on a real device: the app is built for these iPads and iOS 9.3,
and the stream size follows the decoder limit Apple states. If you have one, reports are welcome.

## Tested on

- **iPad 4** (`iPad3,6`, A6X), iOS 10.3.4
- **MacBook Pro 13" 2020** (Intel), macOS 26.7, Xcode 26.6
- **Windows 11** laptop, GeForce RTX 3060 Laptop (~12 ms over the cable at 1408×1056 @ 60 fps)

Measured latency (capture → display): ~3–9 ms at 1664×1248 @ 60 fps.

## iPad setup (iOS 10.3.x)

1. Install the [socket](https://github.com/staturnzz/socket) jailbreak IPA with [Sideloadly](https://sideloadly.io), trust the profile, run **Jailbreak**
   (re-run after every reboot). It is for iOS 10; an iPad on iOS 9.3.x needs a jailbreak made for that system.
2. In Zebra add `https://cydia.akemi.ai/` and install [AppSync Unified](https://github.com/akemin-dayo/AppSync).

## Build

Requires Xcode, Rust, `ldid`, `libimobiledevice`, `ideviceinstaller`, and `iPhoneOS14.5.sdk`
from [theos/sdks](https://github.com/theos/sdks) in `toolchain/`.

```sh
brew install rust ldid libimobiledevice ideviceinstaller
(cd host && cargo build --release)
(cd client && make)
```

## Install & run

```sh
idevicepair pair
ideviceinstaller install client/build/IPadDisplay.ipa
```

Or over the network on a jailbroken iPad with OpenSSH (key login) and `appinst`:
`make -C client install-ssh IPAD_SSH=root@<ipad-ip>`.

**Mac host as a menu-bar app** (recommended):

```sh
SIGN_ID="<code signing identity>" host/macos/make-app.sh --install
```

This builds **ShowMyScreen Host.app**, copies it to `/Applications` and opens it. It lives in the menu bar
(status, log, open at login, updates, quit) and asks for Screen Recording and Accessibility on first launch;
System Audio Recording is asked on the first connection. Pairing is confirmed in a dialog, its code is typed in on the iPad.
Log: `~/Library/Logs/ShowMyScreen/host.log` (today's; one file a day, `host-YYYY-MM-DD.log`, kept for 30 days). Sign with a certificate from your keychain (a self-signed
"Code Signing" certificate is enough). Without `SIGN_ID` the script uses a certificate named
"iPad Display Host Signing" if the keychain has one, otherwise it signs ad hoc and macOS asks for the
permissions again after every rebuild.

**Check for Updates…** in the menu asks GitHub whether a newer version is out; the app also asks by itself, at start and once a day
(the window with the answer has the switch), and the same item then names the version. Nothing is installed by itself: the window opens the
release's page. The request carries the program's name and nothing about you or the computer.

**Windows host** (needs Rust with the MSVC build tools, and for the cable Apple's driver, which comes with iTunes or Apple Devices):

```powershell
cd host; cargo build --release
target\release\ipd-host.exe --install-display-driver   # once, as administrator: the second display's driver
target\release\ipd-host.exe --log-to-file
```

The driver is the [Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver); mirroring works without it, and
`--remove-display-driver` takes it out. The host sits beside the clock. Log: `%LOCALAPPDATA%\ipad-display\logs`.

Or run the host in a terminal (on a Mac the terminal then needs those permissions):

```sh
host/target/release/ipd-host
```

Open **ShowMyScreen** on the iPad. The host reconnects automatically.

**Sound** plays on the iPad (the Mac is muted while it is connected); `--audio computer` keeps it on the Mac.

**Wi-Fi:** use a 5 GHz network if you can (on 2.4 GHz the iPad's Bluetooth and Wi-Fi share the radio). Video and audio travel over encrypted UDP with FEC (capped at 8 Mbit/s until you pick 14 or 20 on the panel; `--wifi-bitrate`). The host listens on port 47801 and announces itself over Bonjour; pick the computer in the menu on
the iPad (it opens on its own when not connected, or with a three-finger hold). The cable always wins when
plugged in. The first time, the computer shows a six-digit code: type it in on the iPad and click
**Pair** on the Mac (in a terminal: answer `y`, or start the host with `--pair`).
After that the pair reconnects without asking. Network traffic is encrypted (X25519 + XChaCha20-Poly1305,
[Monocypher](https://monocypher.org)); USB stays in the clear.

**Gestures:** tap — click (double tap — double click) · drag — drag · long press — hold the left button · two-finger tap — right click ·
two-finger pan — scroll · three-finger tap — switch sound between iPad and computer · three-finger hold — the floating panel (or the list of computers when not connected) · three-finger swipe — like the trackpad: ←/→ desktops, ↑ Mission Control, ↓ App Exposé · pinch — zoom the iPad's own picture (the computer's screen does not change).

**The host's menu** (macOS: the menu bar; Linux: the top bar; Windows: the icon beside the clock): *Show On…* — the devices found on the network or resting on the cable; the ones shown on are checked, and a click on one (or
*Disconnect All…*) disconnects it after a question: it then stays away until it is picked here or picks this computer itself · *Sound…* — this
computer or the device, never both · *Display Mode…* — second display, or a computer's screen mirrored · Block Input from Devices · Trusted Devices.

**Floating panel** (it fades after 6 s untouched): menu (a hold: the computers) · keyboard · stream mode — the speedometer: full sharpness (needle left), balance (top), low
latency (right); a tap moves it on, the session and its sound go on · bitrate cap — 8, 20 or 40 Mbit/s
(over Wi-Fi 8, 14 or 20; each link keeps its own; or auto, for both links: the cap follows the link) · statistics · trackpad (the finger
moves the cursor from where it is, as on a Mac trackpad; a tap and at once a move selects text or drags) · input lock (view only; the computer's menu has
**Block Input from Devices** too, which the iPad cannot lift) · disconnect.
**Menu** (the panel's gear): *Broadcast* — stream mode, bitrate, sound output, screen, disconnect timer; *Control* — trackpad,
view only, pointer speed, panel position, the gestures; *Details* — which indicators to show over the picture, diagnostics, connection
log, about. A tap on the computer's name opens the computers: the ones found, connecting by address, automatic
connection, trusted computers (Forget: it has to pair again), disconnect. A hold on the panel's trackpad, speedometer or
statistics button opens its page.

**Mirroring** (menu → Screen, or the computer's menu): the iPad shows the computer's own screen instead of a second display:
the main one, or with several screens the one picked in the computer's menu. Kept across restarts of the host.

**Keyboard:** the panel's keyboard button. Text is typed as characters; the bar adds Esc, Tab, arrows and one-shot
modifiers by position, the same on every computer: **ctrl**, **⊞ (⌥)** — Win/Super on Windows and Linux,
Option on a Mac — and **alt (⌘)** — Alt on Windows and Linux, Command on a Mac.

**Limitations:** the iPad 4's A6X decoder handles H.264 up to level 4.2, so the default stream is 1664×1248
(native 2048×1536 goes black). `CGVirtualDisplay` is a private macOS API. System audio capture needs macOS 14.2+.

## Linux host (GNOME on Wayland)

Uses Mutter's own D-Bus APIs (virtual monitor, input), PipeWire for capture and GStreamer for H.264
(NVENC on NVIDIA, VA-API on AMD/Intel, x264 otherwise; `IPD_ENCODER=nvenc|nv|va|x264` picks the first to try, `nv` being NVENC through GStreamer; one that fails gives way to the next. On trial: `openh264` on the CPU, with recovery frames like `nvenc` (needs `libopenh264.so.8`)). No root and no portal dialogs; the iPad connects over Wi-Fi.

```sh
sudo apt install libpipewire-0.3-dev libspa-0.2-dev libegl-dev libgles-dev gstreamer1.0-plugins-bad gstreamer1.0-plugins-ugly gstreamer1.0-pipewire
(cd host && cargo build --release)
host/target/release/ipd-host
```

The first time, a notification shows the code: type it in on the iPad and press **Pair** (without a notification
service the terminal asks; `--pair` accepts new iPads without asking).
**Open at Login** in the menu starts the host with the desktop from then on, with the options it runs with now; its log is
then `~/.local/state/showmyscreen/host.log` (today's; one file a day, kept for 30 days), **Open Log** shows it. `--log-to-file` does the same by hand.
The iPad's monitor appears to the right of the others at 200%; arrange it in Settings → Displays.
If GNOME's text scaling is above 100%, the default size grows by it so apps get the same room as from a Mac.
Three-finger swipes: ←/→ workspaces, ↑ overview, ↓ app grid.
The host has a menu in the top bar; plain GNOME (not Ubuntu) needs the AppIndicator extension for it.
**Check for Updates…** in it works as on the Mac (through `curl` or `wget`): the answer is a notification, with a button that turns the daily question off or on.

## Tests

```sh
(cd host && cargo test)      # unit tests and the whole path with a made-up picture; no iPad, no permissions
make -C client test
```

## Backlog

What is next and later (other iPads, iPhone, App Store, Android): [BACKLOG.md](BACKLOG.md). What has been
done: [CHANGELOG.md](CHANGELOG.md).

## Links

- [socket](https://github.com/staturnzz/socket) — iOS 10 jailbreak for 32-bit devices
- [AppSync Unified](https://github.com/akemin-dayo/AppSync)
- [Sideloadly](https://sideloadly.io)

## License

[GNU General Public License, version 3](LICENSE), with a permission for NVIDIA's libraries; versions up to 0.3.1 were under the MIT License.
Details, and the licenses of the libraries inside: [NOTICE.md](NOTICE.md).
