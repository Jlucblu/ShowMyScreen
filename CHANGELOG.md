# Changelog

What has changed for the people who use it. Every step is in the git history, and what is planned is in the [BACKLOG.md](BACKLOG.md).

## 0.3.3 (2026-12-26)

- The project is called **altdisplay** now, before it was ShowMyScreen. Pairings, settings and logs stay where they are; nothing has to be set up again.
- Fixed: a damaged picture was possible for a moment at the start of a session, when the link or the computer was late.
- Shorter documents.

## 0.3.2 (2026-12-26)

- The license is the GNU GPL 3.0. Up to 0.3.1 it was MIT.
- The tests on GitHub run for macOS, Linux and Windows.

## 0.3.1 (2026-12-26)

**New**
- **Windows 11 host:** a second display or mirroring, sound, touches and the keyboard, the icon beside the clock.
- One menu on all three systems: which device to show on, where the sound plays, second display or mirroring.
- Disconnect from the computer's menu; the iPad then stays away until it is picked again or plugged in.
- Trusted devices in the computer's menu, with Forget; before, only the iPad had such a list.
- Check for Updates. Nothing is installed by itself.
- Linux: Open at Login, pairing by a notification, a log in files.

**Safer**
- The pairing code is typed in on the iPad, and there is no pairing without it.
- A computer or an iPad that was forgotten has to pair again.

**Better**
- Linux: a 60 fps video goes out without dropped frames, with less delay (9.4 ms instead of 13.1 over the cable).
- Linux: lost frames are repaired without a large keyframe on NVIDIA cards, and an encoder that fails is replaced during the session.
- Linux: the host's memory no longer grows with every connection, and the computer's screen keeps its scale when the iPad connects.
- Wi-Fi: the automatic bitrate also reacts to delays, not only to lost frames.
- A dead cable is noticed after 2 s instead of 5.

## 0.3.0 (2026-12-23)

- **A new menu on the iPad:** three tabs, all settings in one place, connecting by address.
- **iPad 2, iPad 3 and iPad mini** on iOS 9.3 (not tried on a real device).
- Automatic bitrate, which follows the link.
- Mirroring without black bars, and a choice of the screen to mirror.
- Trackpad mode: a tap and at once a move selects text or drags.
- Linux: mirroring, a menu in the top bar, a change of the stream mode without a new session.

## 0.2.21 (2026-12-22)

The first numbered version: everything since the prototype of 2026-12-10.

- **Hosts** for macOS (a menu-bar app) and for Linux with GNOME on Wayland.
- **The cable and Wi-Fi,** with a change between them by itself. Wi-Fi is encrypted, and a session survives short dropouts.
- **A second display or mirroring,** in three modes from full sharpness to low latency.
- **Touch:** clicks, dragging, scrolling as on a trackpad, three-finger swipes, a trackpad mode, pinch to zoom.
- **An on-screen keyboard** with the computer's modifier keys, in any language.
- **Sound** on the iPad or on the computer.
- **A floating panel** with the settings used most, an input lock and a disconnect timer.
- **Sleep and wake** together with the computer.
- English and Russian.
