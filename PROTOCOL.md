# ShowMyScreen protocol (v2)

The project was called ipad-display: the handshake label `ipad-display/1`, the Bonjour type
`_ipad-display._tcp` and the apps' bundle ids keep that name, so older hosts and iPads still meet.

Transport is TCP. The client (iPad / test viewer) **listens** on port 47800 and the host **connects**:
over USB via usbmuxd (`Connect` to the device port) or directly over TCP.

Every message is `u32 BE length (type + payload)` · `u8 type` · payload. All integers are big-endian.

## Client → host
| Type | Name | Payload |
|---|---|---|
| 0x01 | HELLO | u16 version · u16 screen width px · u16 screen height px · u8 max fps · *optional: u8 language (1 = Russian, otherwise English) · u8 flags (bit 0 = plays audio, bit 1 = decodes Opus, bit 2 = takes recovery frames, bit 3 = prefers low latency: the host sends a smaller stream, at most 1280×960 pixels, which the iPad 4 decodes ~4 ms faster; bit 4 = balance: at most 1440×1080 pixels, exact aspect ratio and whole macroblocks (1408×1056 for the iPad 4), sent together with bit 3 so that an older host, which knows only bit 3, sends its smaller stream) · u8 pixels per point of the screen (1, 2, 3; 0 = not said) · u8 the highest H.264 level decoded, × 10 (41, 42; 0 = not said). The host makes a display of the screen's size in points, HiDPI from 2 pixels per point, and a stream within that level; without them a 1024×768 HiDPI display and level 4.2* |
| 0x02 | FRAME_SHOWN | u32 frame_id — the frame was handed to the display layer · *optional: u32 client clock, ms, when it was (the same clock as POINTER's)* |
| 0x03 | PONG | u64 — echo of the PING value |
| 0x04 | KEYFRAME_REQ | *optional: u8 1 = the decoder was reset and needs a real keyframe* — a frame was lost (see Recovery frames) |
| 0x05 | POINTER | u8 action (0 move, 1 down, 2 up) · u8 button (0 left, 1 right, 2 middle) · u16 x · u16 y (0..65535, screen fraction) · *optional: u32 client clock, ms (send time; the host measures how evenly moves arrive) · u16 press number (see UDP input)* |
| 0x06 | SCROLL | i16 dx · i16 dy — content offset as a screen fraction × 32767; dy > 0 moves content down · *optional: u8 phase, as a trackpad reports a scroll: 1 began, 2 changed, 3 ended, 4 momentum began, 5 momentum, 6 momentum ended (begins and ends may carry no offset); without it the host scrolls as a mouse wheel* |
| 0x07 | AUDIO_MODE | u8 where audio plays: 0 computer, 1 iPad |
| 0x08 | KEY_TEXT | UTF-8 text typed on the iPad (inserted as characters, independent of the keyboard layout) |
| 0x18 | LOG | UTF-8 line from the client (diagnostics; the host prints it as "iPad: …") |
| 0x1A | LEAVING | — the user picked another computer; this session is about to end. A host on the cable then leaves the iPad alone until it is plugged in again |
| 0x1B | STREAM_MODE | u8 mode (0 full sharpness, 1 balance, 2 low latency) — change the stream size in the running session: the host answers STREAM_MODE; no answer within 1.5 s (an older host): the client starts a new session with the mode in HELLO |
| 0x1C | DISPLAY_MODE | u8 what the iPad shows: 0 the second display, 1 the computer's own screen (mirroring) — the host answers DISPLAY_MODE; the computer's menu switches it too, the last switch wins |
| 0x1D | POINTER_REL | trackpad: i16 dx · i16 dy (fractions of the screen shown × 32767) · u8 action (0 move, 1 down, 2 up) · u8 button — the host moves its own cursor from where it is (also after the computer's mouse moved it) and presses there; a host that cannot works out positions from the last one. TCP only |
| 0x1E | INPUT_LOCK | u8 1 = view only from the iPad's side, 0 = lift it — sets only the iPad's own lock (the computer's stays); the host answers INPUT_LOCK. The host starts every session with the iPad's lock off: the client sends it again after connecting |
| 0x1F | STREAM_RATE | u8 the highest bitrate the user wants, Mbit/s: one of the steps in the host's STREAM_RATE, which answers, or 255: automatic, the cap follows the link (only for a host that sends the sixth byte); another value gives the host's own cap. The client keeps a step per link (cable, Wi-Fi), and automatic as one choice for both, and sends it once a session, after the host's first STREAM_RATE |
| 0x19 | WAKE | — wake the computer's sleeping screens (a touch on the dark iPad) |
| 0x13 | IDENTITY | USB only, before HELLO: 32 B the iPad's public key · UTF-8 device name (see USB introduction) |
| 0x14 | BUSY | — the iPad declines this computer (it stays with the one it has, or its user said no) |
| 0x09 | KEY | u16 USB HID usage (page 7: letters, Enter, Esc, arrows, F-keys…) · u8 modifiers (bit 0 Ctrl, 1 Shift, 2 Alt/Option, 3 Cmd/Win; by position, mapped by the host to its own keys: bit 4 the key next to Ctrl — Win/Super on a PC, ⌥ on a Mac; bit 5 the one after — Alt on a PC, ⌘ on a Mac) — a press (down + up) |

## Host → client
| Type | Name | Payload |
|---|---|---|
| 0x81 | CONFIG | u16 width · u16 height · u16 len · SPS · u16 len · PPS |
| 0x82 | FRAME | u32 frame_id · u8 flags (bit 0 = keyframe, bit 2 = recovery frame) · H.264 AVCC (NAL units with 4-byte lengths) |
| 0x83 | PING | u64 host time, µs |
| 0x84 | STATS | UTF-8 line for the overlay, in the client's language |
| 0x85 | AUDIO_CONFIG | u32 sample rate · u8 channels · *optional: u8 codec (0 PCM, 1 Opus)* — sent before the first AUDIO and on change |
| 0x86 | AUDIO | codec 0: PCM, signed 16-bit **little-endian**, interleaved (~5 ms per message); codec 1: one Opus packet (10 ms, CELT low-delay, ~192 kbit/s stereo) |
| 0x87 | AUDIO_STATE | u8 audio mode now in effect (reply to AUDIO_MODE, once after HELLO, and when the computer's menu switches it) |
| 0x8B | INPUT_UDP | — the client's datagrams arrive (see UDP input); sent once per UDP setup · *optional: u8 flags, bit 0 = the host takes 0x24 "shown at" datagrams* |
| 0x8C | STREAM_MODE | u8 mode · u8 applied — 1: the stream changed size in place (the next frame is a keyframe of the new size with its SPS/PPS; the session, its sound and input go on), 0: not on this host — the client starts a new session |
| 0x8D | DISPLAY_MODE | u8 what the iPad shows now (0 second display, 1 mirroring) — after HELLO, only from a host that can mirror (the client offers the switch only then), and on every change. Mirroring: the virtual display is removed and the computer's screen (the main one, or the one picked in the computer's menu) is captured into the same stream: in the screen's own shape, the client fits it whole and draws the bars. POINTER coordinates stay fractions of the client's whole screen, bars included, and the host maps them past the bars |
| 0x8E | NOT_ALLOWED | u8 reason (1 = the computer has no Screen Recording permission) — sent instead of a session: the host makes no virtual display and closes the link; the client says what to do on the computer and does not return there on its own for 30 s (over the cable the host dials again once it is allowed) |
| 0x8F | INPUT_LOCK | u8 flags: bit 0 = locked on the iPad, bit 1 = locked on the computer (its menu's "Block Input from Devices", on Linux "Block Input from iPad") — after HELLO and on every change. While either is set the host drops pointer moves and presses (from TCP and UDP), scrolls and keys, and releases any button held when the lock began; a release still passes. Lifting the computer's lock lifts the iPad's too; the iPad cannot lift the computer's |
| 0x94 | STREAM_RATE | u8 the bitrate cap in effect, Mbit/s · u8 the highest step · u8[3] the steps of this link, lowest first (cable 8, 20, 40; Wi-Fi 8, 14, 20; missing from the first hosts with this message: 8, 20, 40 up to the highest) · *optional: u8 1 = the cap is automatic, 0 = fixed; sent by hosts that can* — after HELLO and on every change; a client offers the setting only when it came. It is a cap: rate control still goes below it on congestion |
| 0x95 | ENDED | — the computer's user disconnected this client from the computer's menu. The client closes the connection and stays disconnected, as after a Disconnect of its own (no `auto=1`), until its user picks a computer, the cable is plugged in again or a computer knocks; the host closes it after 1 s. Over the cable the host leaves the client alone until it is plugged in again or picked in the menu. An older client skips this and returns by itself |
| 0x93 | IDENTITY | USB only: 32 B the computer's public key · UTF-8 computer name — answer to IDENTITY |
| 0x88 | BUSY | UTF-8 "busy" — the host has a session it will not give up (USB takes over from Wi-Fi, not the other way); the link closes |
| 0x8A | SLEEP | u8 1 = the computer's screens are asleep (or the computer is going to sleep), 0 = awake. Sent after HELLO and on every change; the client goes dark and lets the iPad lock itself, and its next touch sends WAKE instead of a click |

## USB introduction

Over USB the link is not encrypted, but the iPad still learns which computer is on the cable: it sends
IDENTITY first, the host answers with its own, and the iPad either goes on with HELLO or answers BUSY (it
is in a session with another computer and its user did not switch; it may ask first, the host waits up to
60 s). The first IDENTITY comes at once: a host that hears nothing for 1 s closes the connection and opens another
(iOS sometimes loses one opened right after the cable went in).

## Secure channel (network connections)

Over Wi-Fi/LAN the client starts with a handshake instead of HELLO; over USB (usbmuxd — the client sees a
loopback peer) it may send HELLO in the clear. A host connecting over the network rejects clear-text clients.

| Step | Dir | Type | Payload |
|---|---|---|---|
| 1 | C→H | 0x10 SEC_HELLO | u8 version (1) · 32 B static key · 32 B ephemeral key · UTF-8 device name |
| 2 | H→C | 0x90 SEC_HELLO | u8 version (1) · 32 B static key · 32 B ephemeral key · 32 B commit = BLAKE2b-256(n_h) · UTF-8 name |
| 3 | C→H | 0x11 SEC_NONCE | 32 B random n_c |
| 4 | H→C | 0x91 SEC_NONCE | 32 B n_h (the client checks it against the commit) |
| 5 | both | 0x12 / 0x92 SEC_CONFIRM | *encrypted* · u8 accepted (1/0) |

Keys are X25519. With `T = "ipad-display/1" ‖ C_static ‖ C_eph ‖ H_static ‖ H_eph ‖ n_c ‖ n_h`:

- `K = BLAKE2b-512(T ‖ X25519(C_eph,H_eph) ‖ X25519(C_static,H_static) ‖ X25519(C_eph,H_static) ‖ X25519(C_static,H_eph))`,
  client→host key = `K[0..32]`, host→client key = `K[32..64]`;
- pairing code = `BLAKE2b-64("sas" ‖ T)` as a big-endian u64, mod 1 000 000, six digits.

**Knock:** a host may also connect to the client over the network on its own. If the client is showing
another computer, it asks its user after step 5 (up to 30 s) and answers **0x14 BUSY** (encrypted, no
payload) instead of HELLO when the user stays or does not answer; the host stops knocking.

The client announces itself as `_ipad-display._tcp` with a TXT record: `id` (first 8 bytes of its static
key, hex), `at` / `atn` (id and name of the computer it shows, absent when free) and `auto=1` when it is
free and its user did not tap Disconnect. A host whose Wi-Fi session with this client ended without
**0x1A LEAVING** or **0x95 ENDED** knocks on it by itself once the client has announced `auto=1` for 8 s (every 15 s at
most, for up to 10 minutes). The client drops `auto=1` while it connects to a computer its user picked.

A side whose stored list already contains the peer's static key accepts on its own; otherwise it asks its
user. The host shows the code; the client does not: its user has to type in what the host shows, and the client
compares it with its own. A host that has accepted (it may know a client that has forgotten it) shows the code
again when the client's SEC_CONFIRM takes longer than 1 s, until it arrives. A
SEC_CONFIRM with 0, or the end of the connection, may come while the client's user is still typing: the client then drops its
question. So does the host while its own user is asked: the client declines after a third wrong code.

A host that does not know the client waits 1 s before it asks its user. A SEC_CONFIRM with 1 within that time comes from a client that knows
the host and has asked for no code: the host answers 0 without a question. The client then ends the pairing on its side too. A client returning
by itself confirms at once. One whose user picked the host, or that was knocked on, first waits for the host's SEC_CONFIRM, which a host that knows
it sends right after SEC_NONCE; after 1 s of silence it asks its user for the code, as with a new host.

The host commits to n_h before it sees n_c, so a man in the middle cannot grind
its keys to make the codes on both screens match. Both sides then remember the peer's static key.

After step 4 every message is encrypted: `u32 BE length` · XChaCha20-Poly1305(type ‖ payload) · 16 B tag,
with a per-direction 24-byte nonce = u64 little-endian message counter (from 0) followed by zeros.

## UDP media (network sessions)

Over Wi-Fi a TCP stream turns every lost packet into a stall (everything behind it waits for the
retransmission), so encrypted sessions move video and audio to UDP; TCP keeps control, input, pings
and acknowledgements. USB stays on TCP.

1. After HELLO the client opens a UDP socket and sends **0x15 UDP** (u16 its UDP port) over TCP.
2. The host answers **0x89 UDP_READY** over TCP, sends a probe datagram (kind 4, empty), then video and
   audio to the client's address and that port, starting with a keyframe.
3. If no datagram arrives within 2 s of UDP_READY the client sends **0x16 UDP_OFF** and the host goes back to TCP.

Datagram: `u64 BE seq` · XChaCha20-Poly1305(body) · 16 B tag. Key = `BLAKE2b-256("ipd-udp/1" ‖ host→client key)`,
nonce = seq as u64 little-endian, then 0x75, then zeros. The seq never repeats within a session: it goes on
across UDP setups (C2H_UDP again after C2H_UDP_OFF), in both directions. Bodies:

| kind | Body |
|---|---|
| 1 video chunk | u32 frame_id · u16 index · u16 count · u8 flags (bit 0 keyframe, bit 1 config prefix, bit 2 recovery frame) · u32 frame length · ≤1200 B |
| 2 parity | the chunk header (index = first chunk of the group) · u16 chunks in group · XOR of those chunks (zero-padded), ≤1200 B |
| 3 audio | u32 seq · payload as in AUDIO (a gap in seq: Opus conceals up to 5 lost packets) |
| 4 probe | — (sent once after UDP_READY) |

A frame is its bytes split into chunks of 1200; each group of 10 chunks gets one parity datagram, so one
loss per group is repaired locally. A group of one chunk gets one too (a copy of it): on a still screen
most frames are a single chunk, and before 2026-12-17 losing it lost the frame. A keyframe with flag bit 1 starts with `u16 len · SPS · u16 len · PPS`.
Missing chunks are requested with **0x17 NACK** (u32 frame_id · u16 count · count × u16 index) over TCP;
count 0 asks for the whole frame: no datagram of it arrived, but one of a newer frame did (an older host
resends nothing). The host keeps recent frames to resend (up to 3 NACKs per frame, 6 for a keyframe). Frames are shown in
order; a complete keyframe skips older gaps. When the next frame is still missing 150 ms after the last
one was shown (400 ms if it is a keyframe), the client drops it together with every frame that depends
on it, asks for a keyframe (**0x04 KEYFRAME_REQ**) and shows nothing but a keyframe and the frames after
it. It asks at most every 300 ms, and again only while video arrives with no keyframe on its way.

## Recovery frames (long-term references)

A lost frame used to cost a keyframe — the largest frame, the most likely to be hit by the next burst of
loss. An encoder with long-term references (VideoToolbox on macOS, on Linux NVENC, or OpenH264 when chosen) marks one now and then; the host
tells it which of them the client has shown (FRAME_SHOWN). For a client that set HELLO flags bit 2,
KEYFRAME_REQ then makes the next frame a **recovery frame** (flags bit 2): a P-frame that refers only to
such a shown reference. It ends the client's wait like a keyframe and, complete, may jump older gaps. A
client whose decoder was reset (display layer failed or flushed, back from the background, new session)
sends KEYFRAME_REQ with payload 1 and waits for a real keyframe. host/macos/ltr-check.sh checks the
encoder: a decoder that missed five frames reproduces the recovery frame and the frames after it. On Linux the tests of
linux_h264.rs do the same, with frames lost anywhere.

## UDP input (network sessions)

On TCP one lost segment holds every later message until it is retransmitted (100–500 ms on the iPad's
Wi-Fi): the cursor stalls, then jumps. So the client also sends datagrams to the port the host's media
comes from, sealed like media datagrams with `BLAKE2b-256("ipd-udp/1" ‖ client→host key)` and their own
seq. Bodies:

| kind | Body |
|---|---|
| 0x21 input | u16 x · u16 y · u32 client ms · u8 n · n × (u16 press number · u8 action (1 down, 2 up) · u8 button · u16 x · u16 y), the last presses, oldest first |
| 0x22 shown | u32 frame_id — as FRAME_SHOWN |
| 0x24 shown at | u32 frame_id · u32 client ms — as FRAME_SHOWN with its time; only to a host whose INPUT_UDP set flags bit 0 |
| 0x23 NACK | as the TCP NACK payload |
| 0x25 probe | empty — sent once a second from the host's first datagram until INPUT_UDP comes, so the way up is proven even when nobody touches the screen |

The host answers the client's first datagram (of any kind; older hosts: the first input datagram) with
**0x8B INPUT_UDP** over TCP; from then on the client sends
moves, frame acknowledgements and NACKs only over UDP (before that, and whenever UDP is off, over TCP).
A position applies only if its datagram is newer than the last applied one. Presses are numbered and go
over UDP (repeated in later datagrams and twice more within 45 ms) **and** over TCP (POINTER with the
number): the host applies each number once, from whichever copy arrives first.

Gestures (tap, long press, two fingers) are recognized by the client; the host only receives mouse events,
so an OS adapter just needs to move the cursor, press buttons and scroll.

Audio is sent only to clients that set the audio flag in HELLO; the mode is kept by the host across
reconnects. In mode 1 the computer's own output is muted while the client is connected. Playing on both at
once was dropped: the iPad lags the computer by tens of milliseconds, which sounds like a strong echo.

Latency is measured on the host: `FRAME_SHOWN arrival − frame capture time − RTT/2`. The touch path is
measured on the client's own clock, so no clock sync is needed: a move's send time (POINTER / input
datagram) against the time the client handed the first frame captured after that move to its display
(FRAME_SHOWN / "shown at"); the host logs the median as "to shown".
