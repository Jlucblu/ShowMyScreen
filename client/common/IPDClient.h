// Shared client: listens on a TCP port, receives H.264 from the host and shows it in an AVSampleBufferDisplayLayer.
// Used by the iPad app (iOS 10+) and by the macOS test viewer.
#import <Foundation/Foundation.h>
#import <AVFoundation/AVFoundation.h>

#define IPD_DEFAULT_PORT 47800
#define IPD_PROTOCOL_VERSION 2 // PROTOCOL.md

typedef NS_ENUM(uint8_t, IPDPointerAction) { IPDPointerMove = 0, IPDPointerDown = 1, IPDPointerUp = 2 };
typedef NS_ENUM(uint8_t, IPDMouseButton) { IPDMouseLeft = 0, IPDMouseRight = 1, IPDMouseMiddle = 2 };

@protocol IPDClientDelegate <NSObject>
// Called on the main thread. An empty status means connected — the label can be hidden.
- (void)ipdClientStatusChanged:(NSString *)status;
- (void)ipdClientStats:(NSString *)stats;
@optional
// Where the host is playing system audio now: 0 computer, 1 iPad.
- (void)ipdClientAudioMode:(uint8_t)mode;
// A computer the device has not paired with wants to connect over the network. Show the code and
// call reply once; without this method such connections are refused.
// These three return the question shown, which ipdClientPromptFinished: names later: several may be open at once.
// forgotten: the iPad did pair with it, but the computer no longer knows the iPad.
- (id)ipdClientPairingRequestFrom:(NSString *)host code:(NSString *)code forgotten:(BOOL)forgotten reply:(void (^)(BOOL accept))reply;
// The computer does not know this iPad, and one of the two users said no to pairing: whatever is kept about it (key: its
// whole key, hex) is out of date, and returning to it by itself would only ask again. Comes before ipdClientConnectFailed:.
- (void)ipdClientPairingRefusedBy:(NSString *)host key:(NSString *)key;
// Another computer was connected by cable while a session runs: switch to it or keep charging only.
// No answer within 30 s keeps the current session; without this method the cable is ignored.
- (id)ipdClientSwitchRequestFrom:(NSString *)host reply:(void (^)(BOOL switchNow))reply;
// Another computer knocked over Wi-Fi while a session runs: switch to it or stay.
// No answer within 30 s stays; without this method such knocks are refused.
- (id)ipdClientKnockFrom:(NSString *)host reply:(void (^)(BOOL switchNow))reply;
// This question is over (answered or timed out): dismiss it, and no other.
- (void)ipdClientPromptFinished:(id)question;
// The computer's screens went to sleep (YES) or woke (NO); sent at the start of every session.
- (void)ipdClientHostAsleep:(BOOL)asleep;
// What the iPad shows: 0 the computer's second display, 1 the computer's own screen (mirroring). Only from
// a host that can switch, after HELLO and on every change (also from the computer's menu).
- (void)ipdClientDisplayMode:(uint8_t)mode;
// View only: bit 0 locked on the iPad, bit 1 locked on the computer (the iPad cannot lift that one). After
// HELLO and on every change; a host without the lock never sends it.
- (void)ipdClientInputLock:(uint8_t)flags;
// The bitrate cap in effect and the steps this link offers, lowest first, Mbit/s. After HELLO and on every change; a
// host without the setting never sends it.
- (void)ipdClientStreamRate:(int)mbit steps:(NSArray<NSNumber *> *)steps wifi:(BOOL)wifi automatic:(int)automatic; // 1 the cap follows the link, 0 fixed, -1 the host cannot
// A session started (over USB or the network) with this computer.
- (void)ipdClientConnectedTo:(NSString *)host usb:(BOOL)usb;
// An outgoing connection failed or the computer refused it.
- (void)ipdClientConnectFailed:(NSString *)reason;
// The computer cannot show its screen until its user allows it (macOS: Screen Recording): the automatic
// return should leave it alone for a while. Comes before ipdClientConnectFailed: with the explanation.
- (void)ipdClientHostNotAllowed;
// The computer's user ended the session from its menu: do not return there by itself. Comes before the status changes.
- (void)ipdClientEndedByHost;
@end

@interface IPDClient : NSObject
@property (nonatomic, weak) id<IPDClientDelegate> delegate;
@property (nonatomic) uint16_t screenWidth;
@property (nonatomic) uint16_t screenHeight;
@property (nonatomic) uint8_t maxFps;
// Pixels per point of the screen: the host makes a display of the same size in points (default 2).
@property (nonatomic) uint8_t screenScale;
// Ask the host for system audio and play it (set before -start).
@property (nonatomic) BOOL audioEnabled;
// The stream size asked for (HELLO flags, read at each HELLO): full sharpness; balance, a medium stream (bits
// 3 and 4: an older host knows only bit 3 and sends its small one); low latency, a small stream the iPad 4
// decodes fastest (bit 3).
typedef NS_ENUM(uint8_t, IPDStreamMode) { IPDStreamQuality = 0, IPDStreamBalanced = 1, IPDStreamLowLatency = 2 };
@property (nonatomic) IPDStreamMode streamMode;
// Name other computers see while pairing.
@property (nonatomic, copy) NSString *deviceName;

- (instancetype)initWithLayer:(AVSampleBufferDisplayLayer *)layer port:(uint16_t)port loopbackOnly:(BOOL)loopbackOnly;
- (void)start;
// App goes to the background / comes back: close the connection and port, then reopen.
// iOS breaks sockets in the background anyway, and the host reconnects on its own.
- (void)suspend;
- (void)resume;
// A short trip to the background keeps the session: -pauseMedia drops video and audio (iOS cannot show
// them there) while the connection stays up and answers pings; -resumeMedia asks for a keyframe and
// carries on. If the app stays away, -suspend ends the session as before.
- (void)pauseMedia;
- (void)resumeMedia;
// Connect to a computer over Wi-Fi. byUser: picked in the menu — ends the current session once
// paired; otherwise (automatic return to the last computer) it never replaces a running session.
- (void)connectToHost:(NSString *)host port:(uint16_t)port byUser:(BOOL)byUser;
// End the current session, and drop every dial under way. Over the cable the computer's immediate redial is refused (BUSY), so the
// session stays ended until the cable is plugged in again or the iPad picks that computer over Wi-Fi.
- (void)disconnect;
// A new stream mode: in the running session the host changes the stream's size in place (the session and its
// sound go on); a host that cannot, or does not answer within 1.5 s, gets a new session. Without a session
// the next HELLO carries it.
- (void)changeStreamMode:(IPDStreamMode)mode;
// Removes the image kept by a restart (the restarted session did not come back).
- (void)clearPicture;
@property (nonatomic, readonly) BOOL connected;
// Bonjour id (first 8 bytes of the key, hex) of the computer the session runs with; nil without one.
@property (nonatomic, readonly) NSString *sessionHostId;
// Its IPv4 address over the network; nil without a session, over the cable or over IPv6. port: the computer's
// own, 0 if it dialed the iPad.
- (NSString *)sessionAddress:(uint16_t *)port;
// An automatic return by a remembered address: only to the computer with this id (sessionHostId).
- (void)returnToHost:(NSString *)host port:(uint16_t)port expecting:(NSString *)hostId;
// Automatic dials under way must not start a session any more (a pick does this by itself).
- (void)cancelAutomaticDials;
// The same for all dials, picks too: another computer is being picked.
- (void)cancelDials;
// A diagnostic line for the host's log (kept until a session runs if there is none).
- (void)log:(NSString *)line;
// Mouse events; x, y are screen fractions 0..1. Safe to call from any thread.
- (void)sendPointer:(IPDPointerAction)action button:(IPDMouseButton)button x:(float)x y:(float)y;
// Trackpad: moves the computer's cursor by dx, dy (fractions of the screen) from where it is, or presses /
// releases a button there (dx, dy 0). Moves too small to send add up. Main thread.
- (void)sendPointerRel:(IPDPointerAction)action button:(IPDMouseButton)button dx:(float)dx dy:(float)dy;
// Content offset in screen fractions; dy > 0 moves content down.
- (void)sendScrollX:(float)dx y:(float)dy;
// phase (SCROLL's optional byte): 1 began, 2 changed, 3 ended, 4 momentum began, 5 momentum, 6 momentum ended
- (void)sendScrollX:(float)dx y:(float)dy phase:(uint8_t)phase;
// Text typed on the iPad (inserted as characters on the computer).
- (void)sendKeyText:(NSString *)text;
// A key press: USB HID usage (page 7) and modifiers (bit 0 Ctrl, 1 Shift, 2 Alt/Option, 3 Cmd/Win).
// By position: bit 4 next to Ctrl (Win/Super or Option), bit 5 the next key (Alt or Cmd).
- (void)sendKey:(uint16_t)hid modifiers:(uint8_t)mods;
// Wake the computer's sleeping screens (a touch on the dark iPad).
- (void)sendWake;
// 0 computer, 1 iPad; the host answers with -ipdClientAudioMode:.
- (void)sendAudioMode:(uint8_t)mode;
// 0 second display, 1 mirroring; the host answers with -ipdClientDisplayMode:.
- (void)sendDisplayMode:(uint8_t)mode;
// View only from the iPad's side (on) or lifted (off); the host answers with -ipdClientInputLock:.
- (void)sendInputLock:(BOOL)on;
// The bitrate cap wanted, Mbit/s: one of the steps, or 255: automatic; the host answers with
// -ipdClientStreamRate:steps:wifi:automatic:, and again whenever the automatic cap moves.
- (void)sendStreamRate:(uint8_t)mbit;
// Holds back pointer moves and presses, scrolls and keys (releases still go, so nothing stays pressed).
@property (nonatomic) BOOL inputLocked;
@end
