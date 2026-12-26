# altdisplay

This project had a single goal: to give an unsupported device a longer life by turning it into a portable monitor for everyday tasks.
There was a chance to try it on different systems, so it ended up working with macOS, Linux (GNOME on Wayland) and Windows 11.

If you try it on other hardware, I would be glad to hear how it went: please leave your feedback in the
[issues](https://github.com/Jlucblu/altdisplay/issues).

What it can do:

- a second display, or a mirror of the computer's screen
- touches, scrolling, a trackpad mode and an on-screen keyboard
- the computer's sound on the iPad
- a low delay: with the cable you can comfortably work and watch video

## Supported iPads

| iPad | System | Stream |
|---|---|---|
| **iPad 4** (A6X) | iOS 10.3.x | 1664×1248 @ 60 fps |
| **iPad 3** (A5X) \* | iOS 9.3.x | 1152×864 @ 60 fps |
| **iPad 2**, **iPad mini** (A5) \* | iOS 9.3.x | 1024×768 @ 60 fps |

\* The app is built for these iPads too, but it has not been tried on a real one yet.

## Tested on

- **iPad 4** (`iPad3,6`, A6X), iOS 10.3.4
- **MacBook Pro 13" 2020** (Intel), macOS 26.7, Xcode 26.6: a delay of about 3–9 ms
- **Linux** laptop, Ubuntu 26.04 with GNOME, GeForce RTX 3060 Laptop: about 9 ms over the cable
- **Windows 11** laptop, GeForce RTX 3060 Laptop: about 12 ms over the cable

The delay is counted from the computer's screen to the iPad's.

## Installation

### 1. Prepare the iPad

The app needs a jailbroken iPad.

1. Install the [socket](https://github.com/staturnzz/socket) jailbreak with [Sideloadly](https://sideloadly.io), trust the profile and run **Jailbreak**
   (again after every restart of the iPad). It is for iOS 10; iOS 9.3.x needs a jailbreak made for that system.
2. In Zebra add `https://cydia.akemi.ai/` and install [AppSync Unified](https://github.com/akemin-dayo/AppSync).

### 2. Put the app on the iPad

The app is built on a Mac. You need Xcode, and `iPhoneOS14.5.sdk` from [theos/sdks](https://github.com/theos/sdks) in `toolchain/`.

```sh
brew install rust ldid libimobiledevice ideviceinstaller
make -C client
idevicepair pair
ideviceinstaller install client/build/IPadDisplay.ipa
```

If the iPad has OpenSSH and `appinst`, it also works over the network: `make -C client install-ssh IPAD_SSH=root@<ipad-ip>`.

### 3. Start the host on the computer

**macOS**

```sh
SIGN_ID="<code signing identity>" host/macos/make-app.sh --install
```

The app appears in the menu bar and asks for Screen Recording and Accessibility. A self-signed certificate is enough; without one
macOS asks for the permissions again after every build. Sound needs macOS 14.2 or newer.

**Linux** (GNOME on Wayland)

```sh
sudo apt install libpipewire-0.3-dev libspa-0.2-dev libegl-dev libgles-dev gstreamer1.0-plugins-bad gstreamer1.0-plugins-ugly gstreamer1.0-pipewire
(cd host && cargo build --release)
host/target/release/ipd-host
```

No root is needed. The menu is in the top bar; outside Ubuntu it needs the AppIndicator extension.

**Windows 11** (Rust with the MSVC build tools; for the cable also iTunes or Apple Devices)

```powershell
cd host; cargo build --release
target\release\ipd-host.exe --install-display-driver   # once, as administrator
target\release\ipd-host.exe --log-to-file
```

The driver is the [Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver), needed for the second display only.
`--remove-display-driver` takes it out again.

## Using it

Open **altdisplay** on the iPad. With the cable it connects by itself. Over Wi-Fi pick the computer in the list; the first time, type in the
code the computer shows. A 5 GHz network works best, and Wi-Fi traffic is encrypted.

- **One finger** clicks and drags, **two fingers** scroll or right-click, **a pinch** zooms the picture.
- **Hold three fingers** for the panel: keyboard, picture quality, trackpad mode, input lock, disconnect.
- **The computer's menu** has the rest: which device to show on, where the sound plays, second display or mirroring, trusted devices, updates.

## Tests

```sh
(cd host && cargo test)      # the host, and the whole path with a made-up picture; no iPad needed
make -C client test
```

## More

- [BACKLOG.md](BACKLOG.md): what is planned
- [CHANGELOG.md](CHANGELOG.md): what has changed
- [PROTOCOL.md](PROTOCOL.md): how the host and the iPad talk to each other

## License

[GNU General Public License, version 3](LICENSE), with a permission for NVIDIA's libraries. Versions up to 0.3.1 were under the MIT License.
The details, and the licenses of the libraries inside, are in [NOTICE.md](NOTICE.md).
