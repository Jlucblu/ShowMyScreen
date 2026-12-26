# Backlog

What is planned, and what is known not to work well yet. What has been done is in the [CHANGELOG.md](CHANGELOG.md).
The measurements behind the decisions are in earlier versions of this file, in the git history.

## Next

1. **Ready-made files in the releases.** So far a release has the source only; the workflow for a `v*` tag runs the tests and builds nothing to download.
2. **Several iPads on one computer,** three at most. Each needs a display, sound and input of its own; the menus and the list of devices are
   ready for it. Limits measured with an RTX 3060 Laptop: the driver allows 12 encoders at once, scaling the picture is enough for about
   four iPads; the graphics in a Ryzen 6800H is enough for two. Not tried: two real iPads, and Wi-Fi with several streams.
3. **iPad 2, iPad 3 and iPad mini** on a real device: is 60 fps steady, then the cable, Wi-Fi, sound, gestures, the keyboard and sleep.
4. **The iPad app says when it is older than the host.**
5. **More tests without an iPad:** the delays and losses seen in real logs, and the iPad's own code with a real decoder.

## Windows

- To check: a fresh installation of the display driver, two screens and a turned one, a laptop with two graphics cards, headphones plugged in
  during a session, Open at Login after a restart, a light and a dark taskbar.
- Rare peaks of 60-100 ms in the capture; the first frames after a pause take 20-40 ms.
- An encoder on the processor for computers whose graphics card has none.
- With Kaspersky on, the first sound may come seconds late.
- An installer.

## Linux

- **Desktops other than GNOME:** KDE, X11, then Sway and Hyprland. First a trial of the `evdi` kernel module, which could serve all of them;
  if it does not work out, the desktop portals (KDE and GNOME).
- NVENC that refuses once is used again without a restart of the host.
- Pointer moves without waiting for GNOME's answer; the keyboard layouts read once instead of for each typed letter.
- A capture session that fails before it starts is closed at once, not only when the host ends.
- Frames straight from the graphics card, about 3 ms less.
- To check: a monitor plugged in during a session, Ubuntu 24.04, Fedora and Debian, computers without NVIDIA.
- A check of what is missing at the start, and packages (.deb, Flatpak or AppImage).

## Later

- Portrait mode.
- iOS 11 and newer, and the iPhone.
- An Android client.
- TestFlight or the App Store; renewing the app's signature automatically.
- HEVC for newer iPads (the iPad 4 cannot decode it).
- The choice of the mirrored screen on the iPad.

## Decided against

- **More than 40 Mbit/s:** the iPad 4's decoder has no room for it.
- **The cursor drawn by the iPad, apart from the video:** it would run ahead of the window it drags.
- **Sound on the iPad and the computer at once:** the small delay sounds like an echo.
- **The iPad's display kept while no iPad is connected:** it would be an empty screen nobody can reach.
- **One software encoder for all systems:** the graphics card's own is sharper at half the bits and leaves the processor free.

## Known issues

**Everywhere**
- The iPad 4's Wi-Fi stops for a moment now and then, sometimes for seconds. The session survives 15 s of silence. A 5 GHz network helps, above
  all with Bluetooth headphones on the iPad.
- The first connection over Wi-Fi after a pause takes a few seconds, and going from Wi-Fi to the cable shows a short hitch.
- A change of the whole screen can take 50-60 ms, also over the cable.
- The iOS 10 keyboard covers half of the screen; the split one (hold its hide key) is smaller.

**macOS**
- The second display uses a private macOS API, which a future version may break.
- Three-finger swipes switch the desktops of the display that has the focus, not of the one under the cursor.
- Starting in mirroring makes the second display for a moment, and windows may jump to it.

**Linux**
- Full-screen games may break when the iPad connects, as GNOME sets up all screens anew. Workaround: a window, or minimize the game first.
- Windows on the iPad's display do not return to their places after a reconnect.
- Three-finger swipes switch the workspaces of the main screen only, GNOME's default.
- The interface looks larger than from a Mac, as GNOME's font is larger; `--display` or a 10 pt font helps.
