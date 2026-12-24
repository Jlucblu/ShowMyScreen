#import "IPDClient.h"
#include "IPDLayerWatch.h"
#include "IPDStallWatch.h"
#include "IPDUdpWatch.h"
#include "IPDDevice.h"
#import "IPDCompat.h"
#import "IPDAudioPlayer.h"
#import "IPDSecure.h"
#import "IPDReassembly.h"
#import "IPDBytes.h"
#import "IPDInput.h"
#import "IPDAudioDecode.h"
#import "IPDDial.h"
#import "IPDDialTicket.h"
#import "IPDEarlyReply.h"
#import <CoreMedia/CoreMedia.h>
#include <sys/sysctl.h>
#include <poll.h>
#import <QuartzCore/QuartzCore.h>
#include <sys/socket.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <arpa/inet.h>
#include <unistd.h>
#include <errno.h>
#include <pthread.h>
#include <netdb.h>

enum {
    C2H_HELLO = 0x01, C2H_FRAME_SHOWN = 0x02, C2H_PONG = 0x03, C2H_KEYFRAME_REQ = 0x04, C2H_POINTER = 0x05, C2H_SCROLL = 0x06, C2H_AUDIO_MODE = 0x07, C2H_KEY_TEXT = 0x08, C2H_KEY = 0x09,
    C2H_SEC_HELLO = 0x10, C2H_SEC_NONCE = 0x11, C2H_SEC_CONFIRM = 0x12, C2H_IDENTITY = 0x13, C2H_BUSY = 0x14, C2H_UDP = 0x15, C2H_UDP_OFF = 0x16, C2H_NACK = 0x17, C2H_LOG = 0x18, C2H_WAKE = 0x19, C2H_LEAVING = 0x1A, C2H_STREAM_MODE = 0x1B, C2H_DISPLAY_MODE = 0x1C, C2H_POINTER_REL = 0x1D, C2H_INPUT_LOCK = 0x1E, C2H_STREAM_RATE = 0x1F,
    H2C_CONFIG = 0x81, H2C_FRAME = 0x82, H2C_PING = 0x83, H2C_STATS = 0x84, H2C_AUDIO_CONFIG = 0x85, H2C_AUDIO = 0x86, H2C_AUDIO_STATE = 0x87,
    H2C_SEC_HELLO = 0x90, H2C_SEC_NONCE = 0x91, H2C_SEC_CONFIRM = 0x92, H2C_IDENTITY = 0x93, H2C_BUSY = 0x88, H2C_UDP_READY = 0x89, H2C_SLEEP = 0x8A, H2C_INPUT_UDP = 0x8B, H2C_STREAM_MODE = 0x8C, H2C_DISPLAY_MODE = 0x8D, H2C_NOT_ALLOWED = 0x8E, H2C_INPUT_LOCK = 0x8F, H2C_STREAM_RATE = 0x94,
};

static double nowSec(void) { return CACurrentMediaTime(); }

static BOOL readFully(int fd, void *buf, size_t n) {
    uint8_t *p = buf;
    while (n) {
        ssize_t r = recv(fd, p, n, 0);
        if (r < 0 && errno == EINTR) continue;
        if (r <= 0) return NO;
        p += r; n -= (size_t)r;
    }
    return YES;
}
static BOOL writeFully(int fd, const void *buf, size_t n) {
    const uint8_t *p = buf;
    while (n) {
        ssize_t r = send(fd, p, n, 0);
        if (r < 0 && errno == EINTR) continue;
        if (r <= 0) return NO;
        p += r; n -= (size_t)r;
    }
    return YES;
}

static uint16_t socketPort(const struct sockaddr_storage *addr) {
    if (addr->ss_family == AF_INET) return ntohs(((const struct sockaddr_in *)addr)->sin_port);
    if (addr->ss_family == AF_INET6) return ntohs(((const struct sockaddr_in6 *)addr)->sin6_port);
    return 0;
}

// One run of the UDP thread: its own stop flag and "done" signal, so stopping a run that does not end in
// time cannot hand a later run's state to it.
@interface IPDUdpRun : NSObject {
@public
    volatile BOOL stop;
    dispatch_semaphore_t done;
}
@end
@implementation IPDUdpRun
@end

@interface IPDClient ()
- (void)send:(uint8_t)type payload:(const uint8_t *)p length:(size_t)n;
- (void)remoteLog:(NSString *)format, ... NS_FORMAT_FUNCTION(1, 2);
- (void)deliverFrame:(uint32_t)frameId flags:(uint8_t)flags data:(const uint8_t *)d length:(size_t)len;
- (void)sendNack:(uint32_t)frameId missing:(const uint16_t *)missing count:(uint16_t)count;
- (void)streamLost;
- (void)reassemblyWantsKeyframe;
@end

@implementation IPDClient {
    AVSampleBufferDisplayLayer *_layer;
    uint16_t _port;
    BOOL _loopback;
    // _lock guards every field marked "lock"; _cond is signalled on resume and when a session ends.
    pthread_mutex_t _lock;
    pthread_cond_t _cond;
    int _fd;                  // lock: socket of the active session, -1 if none
    int _listenFd;            // lock
    BOOL _suspended;          // lock: app is in the background
    BOOL _keepPicture;        // lock: the session ends for a restart (low-latency switch): keep the last image
    double _holdCableUntil;   // lock: a cable session was ended by the user: refuse the host's redial until then
    int _dialsInFlight;       // @synchronized(self): outgoing connections not yet through their handshake
    BOOL _ready, _secure;     // lock: the session is past the handshake / encrypted
    BOOL _sessionUSB;         // lock
    // Dials by their number: a newer pick, or the end of the automatic return, leaves the older ones without effect
    IPDDialState _dials;      // lock; which dials under way still count
    NSUInteger _session;      // lock: sessions so far; a restart is for the one it was asked in
    BOOL _sessionOutgoing;    // lock: this iPad dialed
    BOOL _hasSessionHost;     // lock
    uint8_t _sessionHost[32]; // lock: the active computer's key
    IPDCipher _tx;            // lock
    IPDCipher _rx;            // session thread only
    CMVideoFormatDescriptionRef _fmt; // session thread only
    IPDKeyWait _keyWait; // under _keyLock: the TCP reader and the UDP thread both decode
    pthread_mutex_t _keyLock;
    BOOL _firstShown; // session thread: log the first frame handed to the display
    BOOL _paused;     // under _keyLock: in the background with the session kept, frames are dropped
    IPDAudioPlayer *_audio;
    // UDP media (network sessions): while _udpMedia is set, video arrives on the UDP thread only
    volatile BOOL _udpMedia;
    IPDUdpRun *_udpRun;               // under _upLock: the current UDP thread run (nil: none)
    volatile double _udpReadyAt; // when the host confirmed UDP (0 = not yet): starts the fallback clock
    volatile double _udpRetryAt; // fell back to TCP: offer UDP again at this time (0 = no retry pending)
    volatile double _lastTcpAt;  // when the last message came over TCP (the UDP thread tells a dead UDP path by it)
    volatile BOOL _modeAnswered; // the host answered the last STREAM_MODE (in place or not)
    unsigned _modeAsk;           // main thread: the latest STREAM_MODE asked; only its own timer may restart
    volatile double _tcpSince;   // when TCP's current unbroken run of messages began (see ipd_udp_gone)
    IPDGapMeter _txUdpGap;       // under _upLock: gaps between datagrams sent (the "link 10 s" log line)
    IPDGapMeter _txTcpGap;       // under _lock: gaps between messages sent over TCP
    uint8_t _udpKey[32];
    // input over UDP: datagrams to the host's media port, learnt from its first datagram. Moves,
    // frame acknowledgements and NACKs leave TCP once the host confirms (one lost TCP segment would
    // hold up all of them behind it for a retransmission).
    pthread_mutex_t _upLock;
    pthread_mutex_t _decodeLock;      // one frame into the decoder at a time (TCP and UDP hand over)
    IPDLayerWatch _layerWatch;        // under _decodeLock: is the display layer keeping up (host log)
    IPDStallWatch _stallWatch;        // under _decodeLock: where the stream over the cable stops (host log)
    int _udpFd;                       // under _upLock: the media socket, -1 without one
    struct sockaddr_storage _udpHost; // set before _udpHostKnown
    volatile BOOL _udpHostKnown;
    volatile BOOL _udpInput;          // the host confirmed that it gets them
    volatile BOOL _shownAt;           // ... and takes "shown at" datagrams (frame id + our clock)
    uint8_t _upKey[32];               // under _upLock
    uint64_t _upSeq;                  // under _upLock: the seq (nonce) of the next datagram to the host
    BOOL _upFresh;                    // under _upLock: no UDP set up yet in this session (_upSeq starts over)
    IPDPresses _presses;              // under _upLock
    uint16_t _lastX, _lastY;          // under _upLock: the latest pointer position
    NSMutableArray<NSString *> *_pendingLog; // @synchronized(self)
}

- (instancetype)initWithLayer:(AVSampleBufferDisplayLayer *)layer port:(uint16_t)port loopbackOnly:(BOOL)loopbackOnly {
    if ((self = [super init])) {
        _layer = layer;
        _port = port;
        _loopback = loopbackOnly;
        _fd = -1;
        _listenFd = -1;
        _maxFps = 60;
        _screenScale = 2;
        pthread_mutex_init(&_lock, NULL);
        pthread_mutex_init(&_keyLock, NULL);
        pthread_mutex_init(&_upLock, NULL);
        pthread_mutex_init(&_decodeLock, NULL);
        _udpFd = -1;
        pthread_cond_init(&_cond, NULL);
        _audio = [IPDAudioPlayer new];
    }
    return self;
}

- (void)start {
    NSThread *t = [[NSThread alloc] initWithTarget:self selector:@selector(acceptLoop) object:nil];
    t.qualityOfService = NSQualityOfServiceUserInteractive;
    t.name = @"ipd.listen";
    [t start];
}

- (void)status:(NSString *)s {
    dispatch_async(dispatch_get_main_queue(), ^{ [self.delegate ipdClientStatusChanged:s]; });
}

- (BOOL)connected {
    pthread_mutex_lock(&_lock);
    BOOL c = _fd >= 0 && _ready;
    pthread_mutex_unlock(&_lock);
    return c;
}

- (NSString *)sessionAddress:(uint16_t *)port {
    char ip[INET_ADDRSTRLEN] = "";
    struct sockaddr_storage ss;
    socklen_t sl = sizeof ss;
    pthread_mutex_lock(&_lock);
    BOOL got = _fd >= 0 && _ready && !_sessionUSB && getpeername(_fd, (struct sockaddr *)&ss, &sl) == 0;
    BOOL dialed = _sessionOutgoing;
    pthread_mutex_unlock(&_lock);
    *port = 0;
    if (!got) return nil;
    if (ss.ss_family == AF_INET) {
        inet_ntop(AF_INET, &((struct sockaddr_in *)&ss)->sin_addr, ip, sizeof ip);
    } else if (ss.ss_family == AF_INET6 && IN6_IS_ADDR_V4MAPPED(&((struct sockaddr_in6 *)&ss)->sin6_addr)) {
        inet_ntop(AF_INET, &((struct sockaddr_in6 *)&ss)->sin6_addr.s6_addr[12], ip, sizeof ip);
    }
    if (!ip[0]) return nil;
    if (dialed) *port = socketPort(&ss); // of a computer that dialed in it is a passing one
    return @(ip);
}

- (void)cancelAutomaticDials {
    pthread_mutex_lock(&_lock);
    ipd_dial_cancel_automatic(&_dials);
    pthread_mutex_unlock(&_lock);
}

- (void)cancelDials {
    pthread_mutex_lock(&_lock);
    ipd_dial_cancel(&_dials);
    pthread_mutex_unlock(&_lock);
}

- (NSString *)sessionHostId {
    pthread_mutex_lock(&_lock);
    NSString *s = nil;
    if (_fd >= 0 && _ready && _hasSessionHost) {
        NSMutableString *h = [NSMutableString string];
        for (int i = 0; i < 8; i++) [h appendFormat:@"%02x", _sessionHost[i]];
        s = h;
    }
    pthread_mutex_unlock(&_lock);
    return s;
}

- (void)send:(uint8_t)type payload:(const uint8_t *)p length:(size_t)n {
    pthread_mutex_lock(&_lock);
    [self sendLocked:type payload:p length:n];
    pthread_mutex_unlock(&_lock);
}

// The caller holds _lock.
- (void)sendLocked:(uint8_t)type payload:(const uint8_t *)p length:(size_t)n {
    uint8_t buf[512]; // the largest message is a log line (400 bytes)
    if (n + 5 + 16 > sizeof buf) return;
    buf[4] = type;
    if (n) memcpy(buf + 5, p, n);
    if (_fd >= 0 && _ready) { // nothing goes out before the handshake is done
        size_t body = n + 1;
        if (_secure) { ipd_cipher_seal(&_tx, buf + 4, body); body += 16; }
        wr32(buf, (uint32_t)body);
        // A write that failed or timed out (SO_SNDTIMEO) may have left half a message behind: the stream
        // is broken, so the session ends (the reader sees it) instead of going on corrupted.
        if (writeFully(_fd, buf, body + 4)) {
            ipd_gap_note(&_txTcpGap, nowSec());
        } else {
            [self logLater:[NSString stringWithFormat:@"session ended: a write to the host failed (%s)", strerror(errno)]];
            shutdown(_fd, SHUT_RDWR);
            _ready = NO; // nothing more on this connection
        }
    }
}

// NSLog, and the same line to the host's log (visible even over Wi-Fi without a cable). Lines from
// while no session runs (reconnect attempts and their failures) are kept and sent once one starts.
- (void)remoteLog:(NSString *)format, ... {
    va_list ap;
    va_start(ap, format);
    NSString *line = [[NSString alloc] initWithFormat:format arguments:ap];
    va_end(ap);
    [self log:line];
}

- (void)appendPending:(NSString *)line {
    static NSDateFormatter *fmt;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ fmt = [NSDateFormatter new]; fmt.dateFormat = @"HH:mm:ss"; });
    @synchronized (self) {
        if (!_pendingLog) _pendingLog = [NSMutableArray array];
        [_pendingLog addObject:[NSString stringWithFormat:@"[%@] %@", [fmt stringFromDate:[NSDate date]], line]];
        if (_pendingLog.count > 40) [_pendingLog removeObjectAtIndex:0];
    }
}

- (void)log:(NSString *)line {
    NSLog(@"ipd: %@", line);
    if (self.connected) {
        [self sendLogLine:line];
        return;
    }
    [self appendPending:line];
}

// Kept for the next session even while one runs: the line about a session's end would otherwise go
// out over the connection that just died.
- (void)logLater:(NSString *)line {
    NSLog(@"ipd: %@", line);
    [self appendPending:line];
}

- (void)sendLogLine:(NSString *)line {
    NSData *d = [line dataUsingEncoding:NSUTF8StringEncoding];
    [self send:C2H_LOG payload:d.bytes length:MIN(d.length, (NSUInteger)400)];
}

- (void)flushPendingLog {
    NSArray *lines;
    @synchronized (self) { lines = _pendingLog; _pendingLog = nil; }
    for (NSString *l in lines) [self sendLogLine:[@"(earlier) " stringByAppendingString:l]];
}

// One datagram to the host; NO when UDP is not up (USB, before the host's first datagram, fallback).
- (BOOL)sendUp:(const uint8_t *)body length:(size_t)n {
    if (!_udpMedia || !_udpHostKnown || n > 128) return NO;
    uint8_t dg[8 + 128 + 16];
    pthread_mutex_lock(&_upLock);
    BOOL ok = NO;
    if (_udpFd >= 0) {
        size_t len = ipd_seal_datagram(_upKey, _upSeq++, body, n, dg);
        ok = sendto(_udpFd, dg, len, 0, (const struct sockaddr *)&_udpHost, _udpHost.ss_len) == (ssize_t)len;
        if (ok) ipd_gap_note(&_txUdpGap, nowSec());
    }
    pthread_mutex_unlock(&_upLock);
    return ok;
}

static uint32_t clientMs(void) { return (uint32_t)(uint64_t)(nowSec() * 1000.0); } // send time, for the host's meter

- (void)sendPointer:(IPDPointerAction)action button:(IPDMouseButton)button x:(float)x y:(float)y {
    if (self.inputLocked && action != IPDPointerUp) return;
    uint16_t ux = (uint16_t)(fminf(fmaxf(x, 0), 1) * 65535.0f), uy = (uint16_t)(fminf(fmaxf(y, 0), 1) * 65535.0f);
    uint32_t ms = clientMs();
    uint8_t body[IPD_INPUT_BODY_MAX];
    pthread_mutex_lock(&_upLock);
    uint16_t number = action == IPDPointerMove ? 0 : ipd_presses_add(&_presses, action == IPDPointerDown ? 1 : 2, button, ux, uy);
    _lastX = ux; _lastY = uy;
    size_t bn = ipd_input_body(&_presses, ux, uy, ms, body);
    pthread_mutex_unlock(&_upLock);
    BOOL up = [self sendUp:body length:bn];
    // presses always go over TCP as well (numbered: the host applies whichever copy comes first);
    // moves only until the host confirms that UDP input reaches it
    if (action != IPDPointerMove || !(up && _udpInput)) {
        uint8_t p[12];
        p[0] = (uint8_t)action;
        p[1] = (uint8_t)button;
        wr16(p + 2, ux);
        wr16(p + 4, uy);
        wr32(p + 6, ms);
        wr16(p + 10, number);
        [self send:C2H_POINTER payload:p length:12];
    }
    if (up && action != IPDPointerMove) {
        // later datagrams repeat the press, but the finger may rest for a while: repeat it soon
        for (int i = 0; i < 2; i++)
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (i ? 45 : 15) * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{ [self repeatInput]; });
    }
}

- (void)repeatInput {
    uint8_t body[IPD_INPUT_BODY_MAX];
    pthread_mutex_lock(&_upLock);
    size_t bn = ipd_input_body(&_presses, _lastX, _lastY, clientMs(), body);
    pthread_mutex_unlock(&_upLock);
    [self sendUp:body length:bn];
}

- (void)sendPointerRel:(IPDPointerAction)action button:(IPDMouseButton)button dx:(float)dx dy:(float)dy {
    if (self.inputLocked && action != IPDPointerUp) return;
    static float remX, remY; // the parts too small to send, for the next move
    remX += dx;
    remY += dy;
    int16_t ix = (int16_t)lrintf(fminf(fmaxf(remX, -1), 1) * 32767.0f);
    int16_t iy = (int16_t)lrintf(fminf(fmaxf(remY, -1), 1) * 32767.0f);
    if (action == IPDPointerMove && !ix && !iy) return;
    remX -= ix / 32767.0f;
    remY -= iy / 32767.0f;
    uint8_t p[6];
    wr16(p, (uint16_t)ix);
    wr16(p + 2, (uint16_t)iy);
    p[4] = action;
    p[5] = button;
    [self send:C2H_POINTER_REL payload:p length:6];
}

- (void)sendDisplayMode:(uint8_t)mode {
    [self send:C2H_DISPLAY_MODE payload:&mode length:1];
}

- (void)sendStreamRate:(uint8_t)mbit {
    [self send:C2H_STREAM_RATE payload:&mbit length:1];
}

- (void)sendInputLock:(BOOL)on {
    uint8_t v = on ? 1 : 0;
    [self send:C2H_INPUT_LOCK payload:&v length:1];
}

- (void)sendScrollX:(float)dx y:(float)dy { [self sendScrollX:dx y:dy phase:0]; }

- (void)sendScrollX:(float)dx y:(float)dy phase:(uint8_t)phase {
    if (self.inputLocked) return;
    int16_t ix = (int16_t)lrintf(fminf(fmaxf(dx, -1), 1) * 32767.0f);
    int16_t iy = (int16_t)lrintf(fminf(fmaxf(dy, -1), 1) * 32767.0f);
    BOOL edge = phase == 1 || phase == 3 || phase == 4 || phase == 6; // begins and ends go even without an offset
    if (!ix && !iy && !edge) return;
    uint8_t p[5];
    wr16(p, (uint16_t)ix);
    wr16(p + 2, (uint16_t)iy);
    p[4] = phase;
    [self send:C2H_SCROLL payload:p length:phase ? 5 : 4];
}

- (void)sendKeyText:(NSString *)text {
    if (self.inputLocked) return;
    // in pieces that fit a message, never splitting a character
    __block NSMutableData *piece = [NSMutableData data];
    [text enumerateSubstringsInRange:NSMakeRange(0, text.length) options:NSStringEnumerationByComposedCharacterSequences
                          usingBlock:^(NSString *ch, NSRange r, NSRange er, BOOL *stop) {
        NSData *d = [ch dataUsingEncoding:NSUTF8StringEncoding];
        if (piece.length + d.length > 96) {
            [self send:C2H_KEY_TEXT payload:piece.bytes length:piece.length];
            piece = [NSMutableData data];
        }
        [piece appendData:d];
    }];
    if (piece.length) [self send:C2H_KEY_TEXT payload:piece.bytes length:piece.length];
}

- (void)sendKey:(uint16_t)hid modifiers:(uint8_t)mods {
    if (self.inputLocked) return;
    uint8_t p[3];
    wr16(p, hid);
    p[2] = mods;
    [self send:C2H_KEY payload:p length:3];
}

- (void)sendWake {
    [self send:C2H_WAKE payload:NULL length:0];
}

- (void)sendAudioMode:(uint8_t)mode {
    [self send:C2H_AUDIO_MODE payload:&mode length:1];
}

#pragma mark - lifecycle

- (void)suspend {
    pthread_mutex_lock(&_lock);
    _suspended = YES;
    // shutdown wakes accept/recv blocked in the network threads
    if (_fd >= 0) shutdown(_fd, SHUT_RDWR);
    if (_listenFd >= 0) shutdown(_listenFd, SHUT_RDWR);
    pthread_mutex_unlock(&_lock);
}

- (void)resume {
    pthread_mutex_lock(&_lock);
    _suspended = NO;
    pthread_cond_broadcast(&_cond);
    pthread_mutex_unlock(&_lock);
}

- (void)disconnect {
    pthread_mutex_lock(&_lock);
    // over the cable the computer dials back within a second: refuse that once (BUSY), and it leaves the
    // cable alone until it is plugged in again or the iPad picks it over Wi-Fi
    ipd_dial_disconnected(&_dials); // a computer still being reached must not come up afterwards
    if (_fd >= 0 && _sessionUSB) _holdCableUntil = nowSec() + 3;
    if (_fd >= 0) shutdown(_fd, SHUT_RDWR);
    pthread_mutex_unlock(&_lock);
}

- (void)clearPicture {
    pthread_mutex_lock(&_lock);
    _keepPicture = NO;
    pthread_mutex_unlock(&_lock);
    AVSampleBufferDisplayLayer *layer = _layer;
    dispatch_async(dispatch_get_main_queue(), ^{
        [layer flushAndRemoveImage];
        [self.delegate ipdClientStats:@""];
    });
}

- (void)changeStreamMode:(IPDStreamMode)mode {
    _streamMode = mode;
    pthread_mutex_lock(&_lock);
    BOOL live = _fd >= 0 && _ready;
    const NSUInteger session = _session;
    pthread_mutex_unlock(&_lock);
    if (!live) return; // the next HELLO carries it
    // decided 2026-12-21: the session, its sound and input go on, only the host's stream changes size. An
    // older host does not answer (it skips the message): then the session starts over, as it used to.
    _modeAnswered = NO;
    unsigned ask = ++_modeAsk; // a quick second tap: the first one's timer must not see the second unanswered
    uint8_t m = mode;
    [self send:C2H_STREAM_MODE payload:&m length:1];
    [self log:[NSString stringWithFormat:@"stream mode %u asked in place", m]];
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 1500 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
        if (ask != self->_modeAsk) return; // a later request has its own timer
        if (!self->_modeAnswered) { [self log:@"stream mode: no answer from the host — a new session"]; [self restartSession:session]; }
    });
}

// session: the one it was asked in; another computer's, started since, is left alone.
- (void)restartSession:(NSUInteger)session {
    pthread_mutex_lock(&_lock);
    if (session != _session) {
        pthread_mutex_unlock(&_lock);
        return;
    }
    _modeAsk++; // main thread: the new HELLO carries the mode, no request is pending any more
    int fd = _fd;
    BOOL usb = _sessionUSB;
    if (fd >= 0) _keepPicture = YES; // the next session follows at once: no empty screen meanwhile
    struct sockaddr_storage peer;
    socklen_t pl = sizeof peer;
    BOOL known = fd >= 0 && !usb && getpeername(fd, (struct sockaddr *)&peer, &pl) == 0;
    if (fd >= 0 && usb) shutdown(fd, SHUT_RDWR); // the computer dials the cable again within a second
    pthread_mutex_unlock(&_lock);
    if (!known) return;
    char ip[INET6_ADDRSTRLEN] = "";
    uint16_t port = socketPort(&peer);
    if (peer.ss_family == AF_INET6) {
        inet_ntop(AF_INET6, &((struct sockaddr_in6 *)&peer)->sin6_addr, ip, sizeof ip);
    } else {
        inet_ntop(AF_INET, &((struct sockaddr_in *)&peer)->sin_addr, ip, sizeof ip);
    }
    [self log:[NSString stringWithFormat:@"restarting the session (stream: %@)", _streamMode == IPDStreamLowLatency ? @"low latency" : _streamMode == IPDStreamBalanced ? @"balance" : @"full sharpness"]];
    [self dial:@(ip) port:port byUser:YES restartOf:session expecting:nil]; // takes the session over from the running one
}

- (void)pauseMedia {
    pthread_mutex_lock(&_keyLock);
    _paused = YES;
    _keyWait.waiting = true; // the frames dropped meanwhile break the chain: start again from a keyframe
    _keyWait.needKeyframe = true; // iOS interrupts the display layer in the background
    pthread_mutex_unlock(&_keyLock);
    [_audio pause];
    if (self.connected) [self remoteLog:@"in the background: session kept, video paused"];
}

- (void)resumeMedia {
    pthread_mutex_lock(&_keyLock);
    BOOL was = _paused;
    _paused = NO;
    if (was) _keyWait.lastRequest = nowSec(); // asked right below; the next ask comes only if this is lost
    pthread_mutex_unlock(&_keyLock);
    if (!was) return;
    [_audio resume];
    if (self.connected) {
        uint8_t needKey = 1; // the decoder may have lost its references
        [self send:C2H_KEYFRAME_REQ payload:&needKey length:1]; // a static screen sends nothing that would ask
        [self remoteLog:@"back from the background: asking for a keyframe"];
    }
}

- (BOOL)isSuspended {
    pthread_mutex_lock(&_lock);
    BOOL s = _suspended;
    pthread_mutex_unlock(&_lock);
    return s;
}

static void tuneSocket(int fd) {
    int one = 1;
    setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &one, sizeof one);
    setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &one, sizeof one);
    struct timeval tv = {5, 0}; // the host pings every 100 ms; 5 s of silence = dead link
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv);
}

- (int)openListener {
    int ls = socket(AF_INET, SOCK_STREAM, 0);
    if (ls < 0) return -1;
    int one = 1;
    setsockopt(ls, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one);
    struct sockaddr_in a;
    memset(&a, 0, sizeof a);
    a.sin_len = sizeof a;
    a.sin_family = AF_INET;
    a.sin_port = htons(_port);
    a.sin_addr.s_addr = htonl(_loopback ? INADDR_LOOPBACK : INADDR_ANY);
    if (bind(ls, (struct sockaddr *)&a, sizeof a) < 0 || listen(ls, 4) < 0) {
        [self status:[NSString stringWithFormat:NSLocalizedString(@"Port %u is busy: %s", nil), _port, strerror(errno)]];
        close(ls);
        return -1;
    }
    return ls;
}

// Accepts connections from computers: over USB (usbmuxd, seen as loopback) or a computer knocking over
// Wi-Fi. Each connection gets its own thread, so a cable can arrive while a Wi-Fi session runs.
// The listening socket is recreated after the app was suspended: iOS marks it defunct.
- (void)acceptLoop {
    for (;;) {
        pthread_mutex_lock(&_lock);
        while (_suspended) pthread_cond_wait(&_cond, &_lock);
        pthread_mutex_unlock(&_lock);

        int ls = [self openListener];
        if (ls < 0) { sleep(1); continue; }
        pthread_mutex_lock(&_lock);
        _listenFd = ls;
        pthread_mutex_unlock(&_lock);
        NSLog(@"ipd: listening on %u", _port);
        if (!self.connected) [self status:NSLocalizedString(@"Waiting for host…", nil)];

        for (;;) {
            int fd = accept(ls, NULL, NULL);
            if (fd < 0) {
                if (errno == EINTR) continue;
                break; // closed on backgrounding or broken by the system — recreate it
            }
            if ([self isSuspended]) { close(fd); break; }
            tuneSocket(fd);
            [self logLater:@"connection accepted (cable or knock)"];
            [ipdThread(^{ [self handleConnection:fd ticket:NULL expecting:nil redial:nil]; }) start];
        }

        pthread_mutex_lock(&_lock);
        _listenFd = -1;
        pthread_mutex_unlock(&_lock);
        close(ls);
        if (![self isSuspended]) usleep(200 * 1000); // avoid spinning if the socket broke on its own
    }
}

- (void)connectToHost:(NSString *)host port:(uint16_t)port byUser:(BOOL)byUser {
    [self dial:host port:port byUser:byUser restartOf:0 expecting:nil];
}

- (void)returnToHost:(NSString *)host port:(uint16_t)port expecting:(NSString *)hostId {
    [self dial:host port:port byUser:NO restartOf:0 expecting:hostId];
}

// A pick is the user's latest choice: every dial before it is void. A restart (session not 0) is not a pick, it
// only replaces the session it was asked in.
- (void)dial:(NSString *)host port:(uint16_t)port byUser:(BOOL)byUser restartOf:(NSUInteger)session expecting:(NSString *)hostId {
    // One automatic dial at a time: on a dead radio dials used to hang in connect() and all fire together
    // when it came back, replacing each other's sessions (2026-12-16 07:00). A picked computer always dials.
    @synchronized (self) {
        if (!byUser && _dialsInFlight > 0) {
            [self logLater:[NSString stringWithFormat:@"automatic return skipped: a dial to %@ is still under way", host]];
            return;
        }
        _dialsInFlight++;
    }
    pthread_mutex_lock(&_lock);
    const IPDDialTicket ticket = ipd_dial_ticket(&_dials, byUser, session);
    pthread_mutex_unlock(&_lock);
    [ipdThread(^{
        int err = 0;
        int fd = ipd_dial(host.UTF8String, port, 4000, &err); // a few seconds, not the system's SYN retries
        if (fd < 0) {
            [self dialOver];
            [self logLater:[NSString stringWithFormat:@"could not reach %@:%u (%s, %@)", host, port, strerror(err), byUser ? @"picked" : @"automatic"]];
            if (byUser) [self failed:[NSString stringWithFormat:NSLocalizedString(@"Could not reach %@.", nil), host] pick:ticket.number];
            return;
        }
        tuneSocket(fd);
        struct sockaddr_storage me;
        socklen_t ml = sizeof me;
        uint16_t lport = getsockname(fd, (struct sockaddr *)&me, &ml) == 0 ? socketPort(&me) : 0;
        [self logLater:[NSString stringWithFormat:@"dialed %@:%u from port %u (%@)", host, port, lport, byUser ? @"picked" : @"automatic"]];
        [self handleConnection:fd ticket:&ticket expecting:hostId redial:^int {
            int e = 0, again = ipd_dial(host.UTF8String, port, 4000, &e);
            if (again >= 0) tuneSocket(again);
            return again;
        }];
    }) start];
}

- (void)dialOver {
    @synchronized (self) { _dialsInFlight--; }
}

// The computer ended the running session.
- (void)failed:(NSString *)reason {
    pthread_mutex_lock(&_lock);
    NSUInteger now = _dials.pick;
    pthread_mutex_unlock(&_lock);
    [self failed:reason pick:now];
}

// A pick that a later one has replaced fails silently.
- (void)failed:(NSString *)reason pick:(NSUInteger)number {
    dispatch_async(dispatch_get_main_queue(), ^{
        pthread_mutex_lock(&self->_lock);
        BOOL latest = number == self->_dials.pick;
        pthread_mutex_unlock(&self->_lock);
        if (latest && [self.delegate respondsToSelector:@selector(ipdClientConnectFailed:)]) [self.delegate ipdClientConnectFailed:reason];
    });
}

#pragma mark - connections

typedef enum { IPDRefusedNot, IPDRefusedBackground, IPDRefusedForgotten, IPDRefusedOvertaken } IPDRefusal;

// How a handshake ended. Asks: the computer does not know this iPad any more and is asking its user (automatic dials
// only). Forgotten, Refused: it does not know this iPad and one of the users said no; Forgotten: the iPad did know it.
typedef enum { IPDHandFailed, IPDHandDone, IPDHandAsks, IPDHandForgotten, IPDHandRefused } IPDHand;

// A computer that knows this iPad confirms right after its nonce; one that is silent for longer is asking its user (s).
static const double kKnownAnswersIn = 1;

static NSString *hexOf(const uint8_t *b, int n) {
    NSMutableString *s = [NSMutableString stringWithCapacity:n * 2];
    for (int i = 0; i < n; i++) [s appendFormat:@"%02x", b[i]];
    return s;
}

static BOOL writeMsg(int fd, uint8_t type, const void *p, size_t n) {
    uint8_t *buf = malloc(n + 5);
    wr32(buf, (uint32_t)(n + 1));
    buf[4] = type;
    if (n) memcpy(buf + 5, p, n);
    BOOL ok = writeFully(fd, buf, n + 5);
    free(buf);
    return ok;
}

// One encrypted message with no payload (before the session's own send path exists).
static BOOL writeSealed(int fd, IPDCipher *tx, uint8_t type) {
    uint8_t buf[4 + 1 + 16];
    buf[4] = type;
    ipd_cipher_seal(tx, buf + 4, 1);
    wr32(buf, 17);
    return writeFully(fd, buf, sizeof buf);
}

// Reads one clear-text message; returns its payload or nil.
static NSData *readMsg(int fd, uint8_t *type) {
    uint8_t hdr[5];
    if (!readFully(fd, hdr, 5)) return nil;
    uint32_t len = rd32(hdr);
    if (len < 1 || len > 4096) return nil;
    NSMutableData *d = [NSMutableData dataWithLength:len - 1];
    if (len > 1 && !readFully(fd, d.mutableBytes, len - 1)) return nil;
    *type = hdr[4];
    return d;
}

static BOOL isLoopbackPeer(int fd) {
    struct sockaddr_storage ss;
    socklen_t sl = sizeof ss;
    if (getpeername(fd, (struct sockaddr *)&ss, &sl) != 0) return NO;
    if (ss.ss_family == AF_INET) return ntohl(((struct sockaddr_in *)&ss)->sin_addr.s_addr) >> 24 == 127;
    if (ss.ss_family == AF_INET6) return IN6_IS_ADDR_LOOPBACK(&((struct sockaddr_in6 *)&ss)->sin6_addr);
    return NO;
}

- (NSData *)deviceNameData {
    return [(self.deviceName ?: @"iPad") dataUsingEncoding:NSUTF8StringEncoding];
}

// Runs a delegate prompt on the main thread and waits for the answer (NO after the timeout, or once the dial it
// is about no longer counts: the question goes away with it).
- (BOOL)ask:(id (^)(void (^reply)(BOOL)))prompt timeout:(int)seconds ticket:(const IPDDialTicket *)ticket over:(BOOL (^)(void))over {
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    __block BOOL accepted = NO, answered = NO;
    __block id question = nil;
    dispatch_async(dispatch_get_main_queue(), ^{
        question = prompt(^(BOOL ok) {
            if (answered) return;
            answered = YES;
            accepted = ok;
            dispatch_semaphore_signal(sem);
        });
    });
    const double until = nowSec() + seconds;
    BOOL inTime = NO;
    while (!inTime && nowSec() < until && [self stillWanted:ticket] && !(over && over()))
        inTime = dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 300 * NSEC_PER_MSEC)) == 0;
    dispatch_sync(dispatch_get_main_queue(), ^{
        answered = YES; // a late tap must not count
        if (question && [self.delegate respondsToSelector:@selector(ipdClientPromptFinished:)]) [self.delegate ipdClientPromptFinished:question];
        question = nil; // a view: let go of on the main thread
    });
    return inTime && accepted;
}

// ticket: of a dial; NULL for a connection a computer made (cable or knock). redial: connects to the same address again.
- (void)handleConnection:(int)fd ticket:(const IPDDialTicket *)ticket expecting:(NSString *)hostId redial:(int (^)(void))redial {
    const BOOL outgoing = ticket != NULL, byUser = ticket && ticket->user;
    const NSUInteger number = ticket ? ticket->number : 0;
    BOOL usb = !outgoing && isLoopbackPeer(fd);
    IPDCipher tx, rx;
    memset(&tx, 0, sizeof tx); memset(&rx, 0, sizeof rx);
    uint8_t hostKey[32] = {0};
    NSString *hostName = @"?";
    NSUInteger asked = 0; // the session a computer that came by itself may replace

    if (usb) {
        // introduce ourselves and learn which computer this is
        uint8_t spk[32];
        [IPDSecure.shared copyPublicKey:spk];
        NSMutableData *me = [NSMutableData dataWithBytes:spk length:32];
        [me appendData:self.deviceNameData];
        uint8_t type = 0;
        NSData *them = writeMsg(fd, C2H_IDENTITY, me.bytes, me.length) ? readMsg(fd, &type) : nil;
        if (!them || type != H2C_IDENTITY || them.length < 32) { close(fd); return; }
        memcpy(hostKey, them.bytes, 32);
        hostName = [[NSString alloc] initWithBytes:(const uint8_t *)them.bytes + 32 length:them.length - 32 encoding:NSUTF8StringEncoding] ?: @"?";

        pthread_mutex_lock(&_lock);
        BOOL busy = _fd >= 0;
        BOOL same = _hasSessionHost && memcmp(_sessionHost, hostKey, 32) == 0;
        asked = _session;
        BOOL hold = nowSec() < _holdCableUntil; // also while the ended session is still winding down
        if (hold) _holdCableUntil = 0; // once: a cable plugged in later connects
        pthread_mutex_unlock(&_lock);
        if (hold) {
            [self log:@"cable refused: the session over it was just ended on the iPad"];
            writeMsg(fd, C2H_BUSY, NULL, 0);
            close(fd);
            return;
        }
        // the same computer over a cable just upgrades the link; another one asks first
        if (busy && !same) {
            BOOL take = [self respondsToSwitch] && [self ask:^id(void (^reply)(BOOL)) {
                return [self.delegate ipdClientSwitchRequestFrom:hostName reply:reply];
            } timeout:30 ticket:NULL over:nil];
            if (!take) {
                writeMsg(fd, C2H_BUSY, NULL, 0);
                close(fd);
                return;
            }
        }
    } else {
        IPDHand hand = [self handshake:fd ticket:ticket confirmFirst:outgoing && !byUser tx:&tx rx:&rx hostKey:hostKey hostName:&hostName expecting:hostId];
        if (hand == IPDHandAsks) {
            // The computer has our yes already: whoever pressed Pair there now would have compared nothing. Hanging up takes
            // its question away; on a new connection the iPad asks for the code, as with a new computer.
            [self logLater:@"the computer does not know this iPad any more: connecting again to pair"];
            close(fd);
            usleep(1000 * 1000); // its question needs a moment to go: one at a time there
            fd = [self stillWanted:ticket] ? redial() : -1;
            hand = fd < 0 ? IPDHandFailed : [self handshake:fd ticket:ticket confirmFirst:NO tx:&tx rx:&rx hostKey:hostKey hostName:&hostName expecting:hostId];
        }
        if (outgoing) [self dialOver]; // until here: an automatic dial beside a question would be refused for it
        if (hand != IPDHandDone) {
            if (fd >= 0) close(fd);
            const BOOL forgotten = hand == IPDHandForgotten;
            if ((forgotten || hand == IPDHandRefused) && [self stillWanted:ticket]) {
                NSString *key = hexOf(hostKey, 32);
                dispatch_async(dispatch_get_main_queue(), ^{
                    if ([self.delegate respondsToSelector:@selector(ipdClientPairingRefusedBy:key:)]) [self.delegate ipdClientPairingRefusedBy:hostName key:key];
                });
            }
            NSString *why = forgotten ? [NSString stringWithFormat:NSLocalizedString(@"“%@” has forgotten this iPad. Connect again to pair.", nil), hostName]
                                      : NSLocalizedString(@"Not connected: pairing was declined or the computer did not answer.", nil);
            if (byUser) [self failed:why pick:number];
            else if (forgotten && !self.connected && [self stillWanted:ticket]) [self failed:why];
            return;
        }
        pthread_mutex_lock(&_lock);
        BOOL busy = _fd >= 0;
        BOOL same = _hasSessionHost && memcmp(_sessionHost, hostKey, 32) == 0;
        asked = _session;
        pthread_mutex_unlock(&_lock);
        // A computer picked in the menu replaces a running session. An automatic return to the last
        // computer never does (the cable may have just taken over). Another computer knocking asks
        // first; no answer within 30 s keeps the current one, and the knocker is told so (BUSY).
        if (!byUser && busy) {
            BOOL take = !outgoing && !same && [self respondsToKnock] && [self ask:^id(void (^reply)(BOOL)) {
                return [self.delegate ipdClientKnockFrom:hostName reply:reply];
            } timeout:30 ticket:NULL over:nil];
            if (!take) {
                [self log:[NSString stringWithFormat:@"not replacing the running session (%@)", outgoing ? @"automatic return" : same ? @"same computer" : @"declined"]];
                if (!outgoing) writeSealed(fd, &tx, C2H_BUSY);
                ipd_cipher_wipe(&tx);
                ipd_cipher_wipe(&rx);
                close(fd);
                return;
            }
            [self log:[NSString stringWithFormat:@"switching to %@ (knock accepted)", hostName]];
        }
    }

    // take over: end the current session (if any) and wait until it has cleaned up
    pthread_mutex_lock(&_lock);
    double waitFrom = nowSec();
    // A connection that no longer counts leaves the running session alone. Checked in the hold of the lock that takes
    // the session over, and after every wait, which lets others in: the app may have gone to the background, the
    // computer been forgotten, another session started.
    IPDRefusal no = [self refusalLocked:ticket usb:usb key:hostKey asked:asked ending:0];
    const NSUInteger ending = _session;
    // leaving another computer for this one: tell it, so a cable host does not come straight back (it waits until the
    // cable is plugged in again, as after "Charge only"); in the same hold, or a session started since would hear it
    if (!no && _fd >= 0 && _ready && !(_hasSessionHost && memcmp(_sessionHost, hostKey, 32) == 0))
        [self sendLocked:C2H_LEAVING payload:NULL length:0];
    while (!no && _fd >= 0) {
        shutdown(_fd, SHUT_RDWR);
        pthread_cond_wait(&_cond, &_lock);
        no = [self refusalLocked:ticket usb:usb key:hostKey asked:asked ending:ending];
    }
    if (no) {
        pthread_mutex_unlock(&_lock);
        [self refuse:no fd:fd tx:&tx rx:&rx ticket:ticket];
        return;
    }
    double waited = nowSec() - waitFrom;
    _keepPicture = NO; // the previous session has cleaned up (it read the flag)
    _fd = fd;
    // writes happen under _lock: one stuck behind a full send buffer must not hold everything else up for
    // long (5 s: a Wi-Fi dropout of a few seconds does not fill the buffer, a dead connection does)
    struct timeval sendWait = {5, 0};
    setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &sendWait, sizeof sendWait);
    _secure = !usb;
    _tx = tx;
    _sessionUSB = usb;
    _sessionOutgoing = outgoing;
    _session++;
    _hasSessionHost = YES;
    memcpy(_sessionHost, hostKey, 32);
    _rx = rx;
    _ready = YES;
    // HELLO first, in the same hold of the lock that made the session ready: a touch or a log line sent
    // from another thread in between used to reach the host before it ("expected HELLO", session over)
    uint8_t hello[11];
    [self helloPayload:hello];
    [self sendLocked:C2H_HELLO payload:hello length:sizeof hello];
    pthread_mutex_unlock(&_lock);
    // not _upSeq = 0 here: the previous session's UDP thread may still be sealing with its key
    pthread_mutex_lock(&_upLock);
    _upFresh = YES;
    ipd_presses_clear(&_presses); // the host of a new session would apply the last session's clicks again
    pthread_mutex_unlock(&_upLock);
    [self logLater:[NSString stringWithFormat:@"session started (%@, %@%@)", usb ? @"USB" : @"Wi-Fi", hostName,
                    waited > 0.3 ? [NSString stringWithFormat:@", after waiting %.1f s for the previous one to end", waited] : @""]];
    dispatch_async(dispatch_get_main_queue(), ^{
        if ([self.delegate respondsToSelector:@selector(ipdClientConnectedTo:usb:)]) [self.delegate ipdClientConnectedTo:hostName usb:usb];
    });
    ipd_cipher_wipe(&tx);
    ipd_cipher_wipe(&rx);

    [self status:@""];
    @autoreleasepool { [self serve:fd]; }

    pthread_mutex_lock(&_lock);
    _ready = NO;
    _secure = NO;
    _hasSessionHost = NO;
    ipd_cipher_wipe(&_tx);
    ipd_cipher_wipe(&_rx); // before handing over: the next session sets its own keys
    _fd = -1;
    BOOL suspended = _suspended;
    BOOL keep = _keepPicture;
    pthread_cond_broadcast(&_cond);
    pthread_mutex_unlock(&_lock);
    close(fd);

    AVSampleBufferDisplayLayer *layer = _layer;
    dispatch_async(dispatch_get_main_queue(), ^{
        if (keep) { [layer flush]; return; } // a restart: the last image and the stats stay until the next session
        [layer flushAndRemoveImage];
        [self.delegate ipdClientStats:@""];
    });
    if (!suspended && !self.connected) [self status:NSLocalizedString(@"Waiting for host…", nil)];
}

// Holding _lock. A computer that came by itself has no ticket and is asked about elsewhere.
- (BOOL)stillWantedLocked:(const IPDDialTicket *)ticket {
    return !ticket || ipd_dial_wanted(ticket, &_dials, _session, _fd >= 0);
}

- (BOOL)stillWanted:(const IPDDialTicket *)ticket {
    pthread_mutex_lock(&_lock);
    BOOL wanted = [self stillWantedLocked:ticket];
    pthread_mutex_unlock(&_lock);
    return wanted;
}

// Holding _lock: why this connection may not start a session. ending: the session it already waits for to end, or 0.
- (IPDRefusal)refusalLocked:(const IPDDialTicket *)ticket usb:(BOOL)usb key:(const uint8_t *)key asked:(NSUInteger)asked ending:(NSUInteger)ending {
    if (_suspended) return IPDRefusedBackground;
    const BOOL running = _fd >= 0;
    const BOOL counts = !ticket ? ipd_arrival_goes_on(asked, _session, running, usb && _hasSessionHost && memcmp(_sessionHost, key, 32) == 0)
                      : ending ? ipd_dial_goes_on(ticket, &_dials, ending, _session, running)
                               : [self stillWantedLocked:ticket];
    if (!counts) return IPDRefusedOvertaken;
    // the pairing was checked at the start: Forget either is seen here or finds the session to end
    return !usb && ![IPDSecure.shared trustedNameForKey:key] ? IPDRefusedForgotten : IPDRefusedNot;
}

- (void)refuse:(IPDRefusal)why fd:(int)fd tx:(IPDCipher *)tx rx:(IPDCipher *)rx ticket:(const IPDDialTicket *)ticket {
    ipd_cipher_wipe(tx);
    ipd_cipher_wipe(rx);
    close(fd);
    [self logLater:why == IPDRefusedBackground ? @"connection dropped: the app is in the background"
                 : why == IPDRefusedForgotten  ? @"connection dropped: the computer was forgotten meanwhile"
                                               : @"connection dropped: another choice or session came first"];
    if (why == IPDRefusedOvertaken || !ticket || !ticket->user) return;
    [self failed:why == IPDRefusedBackground ? NSLocalizedString(@"Waiting for host…", nil)
                                             : NSLocalizedString(@"Not connected: pairing was declined or the computer did not answer.", nil) pick:ticket->number];
}

- (BOOL)respondsToKnock {
    return [self.delegate respondsToSelector:@selector(ipdClientKnockFrom:reply:)];
}

- (BOOL)respondsToSwitch {
    return [self.delegate respondsToSelector:@selector(ipdClientSwitchRequestFrom:reply:)];
}

// ---- secure handshake (network connections; see PROTOCOL.md) ----

// confirmFirst: an automatic return tells a computer it knows yes at once. The host tells it by that from a pick by hand, and after
// a no or Forget there refuses it for a minute without a question (secure.rs, QUIET).
- (IPDHand)handshake:(int)fd ticket:(const IPDDialTicket *)ticket confirmFirst:(BOOL)confirmFirst tx:(IPDCipher *)tx rx:(IPDCipher *)rx hostKey:(uint8_t[32])hs hostName:(NSString **)hostName expecting:(NSString *)hostId {
    struct timeval longWait = {120, 0}, normal = {5, 0}; // pairing waits for people on both sides, the steps before it for nobody
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &normal, sizeof normal);

    uint8_t ssk[32], spk[32], esk[32], epk[32], nc[32];
    [IPDSecure.shared copySecretKey:ssk publicKey:spk];
    arc4random_buf(esk, 32);
    arc4random_buf(nc, 32);
    ipd_x25519_public(epk, esk);

    NSMutableData *hello = [NSMutableData dataWithBytes:(uint8_t[]){1} length:1];
    [hello appendBytes:spk length:32];
    [hello appendBytes:epk length:32];
    [hello appendData:self.deviceNameData];
    // a dial another choice has overtaken asks nothing, and pairs with nobody
    BOOL ok = [self stillWanted:ticket] && writeMsg(fd, C2H_SEC_HELLO, hello.bytes, hello.length);

    uint8_t type = 0;
    NSData *h = ok ? readMsg(fd, &type) : nil;
    ok = h && type == H2C_SEC_HELLO && h.length >= 97 && ((const uint8_t *)h.bytes)[0] == 1;
    uint8_t he[32], commit[32], nh[32];
    if (ok) {
        const uint8_t *b = h.bytes;
        memcpy(hs, b + 1, 32); memcpy(he, b + 33, 32); memcpy(commit, b + 65, 32);
        *hostName = [[NSString alloc] initWithBytes:b + 97 length:h.length - 97 encoding:NSUTF8StringEncoding] ?: @"?";
        if (hostId) { // a remembered address may belong to another computer by now: no question, no session
            ok = [hexOf(hs, 8) isEqualToString:hostId];
        }
        ok = ok && writeMsg(fd, C2H_SEC_NONCE, nc, 32);
    }
    NSData *n = ok ? readMsg(fd, &type) : nil;
    ok = n && type == H2C_SEC_NONCE && n.length == 32;
    if (ok) {
        memcpy(nh, n.bytes, 32);
        uint8_t check[32];
        ipd_blake2b(check, 32, nh, 32);
        ok = memcmp(check, commit, 32) == 0; // the host committed to n_h before seeing n_c
    }
    IPDHand hand = IPDHandFailed;
    if (ok) {
        uint8_t t[14 + 32 * 6 + 32 * 4];
        size_t tl = 14;
        memcpy(t, "ipad-display/1", 14);
        const uint8_t *parts[6] = {spk, epk, hs, he, nc, nh};
        for (int i = 0; i < 6; i++) { memcpy(t + tl, parts[i], 32); tl += 32; }
        size_t transcript = tl;
        ipd_x25519(t + tl, esk, he); tl += 32; // eph·eph
        ipd_x25519(t + tl, ssk, hs); tl += 32; // static·static
        ipd_x25519(t + tl, esk, hs); tl += 32; // C eph · H static
        ipd_x25519(t + tl, ssk, he); tl += 32; // C static · H eph
        uint8_t k[64];
        ipd_blake2b(k, 64, t, tl);
        ipd_cipher_init(tx, k);
        ipd_cipher_init(rx, k + 32);
        ipd_wipe(k, 64);

        uint8_t sasIn[3 + sizeof t];
        memcpy(sasIn, "sas", 3);
        memcpy(sasIn + 3, t, transcript);
        uint8_t sas[8];
        ipd_blake2b(sas, 8, sasIn, 3 + transcript);
        ipd_wipe(t, sizeof t);
        uint64_t v = 0;
        for (int i = 0; i < 8; i++) v = v << 8 | sas[i];
        uint32_t code = (uint32_t)(v % 1000000);

        uint8_t reply[4 + 2 + 16], *const r = reply; // a block cannot hold an array
        __block BOOL answered = NO, hostAccepts = NO, hostRefuses = NO, gone = NO; // refuses: its own no, not a broken message
        void (^openReply)(void) = ^{
            answered = YES;
            BOOL genuine = rd32(r) == 18 && ipd_cipher_open(rx, r + 4, 18) && r[4] == H2C_SEC_CONFIRM;
            hostAccepts = genuine && r[5] == 1;
            hostRefuses = genuine && r[5] == 0;
        };
        // the computer said no, or went away, while the user is still typing: the question has nothing left to ask
        BOOL (^over)(void) = ^BOOL {
            IPDEarlyReply e = ipd_early_reply(fd, answered ? NULL : r, 4 + 2 + 16);
            if (e == IPDReplyHere) openReply();
            gone = e == IPDReplyGone;
            return gone || (answered && !hostAccepts);
        };

        BOOL (^confirm)(BOOL) = ^BOOL(BOOL yes) {
            uint8_t msg[4 + 2 + 16];
            msg[4] = C2H_SEC_CONFIRM;
            msg[5] = yes ? 1 : 0;
            ipd_cipher_seal(tx, msg + 4, 2);
            wr32(msg, 2 + 16);
            return writeFully(fd, msg, sizeof msg);
        };

        const BOOL known = [IPDSecure.shared trustedNameForKey:hs] != nil, confirmed = known && confirmFirst;
        if (confirmed) ok = [self stillWanted:ticket] && confirm(YES);
        BOOL silent = NO; // the iPad knows the computer, the computer does not know the iPad
        if (known && ok) {
            const double until = nowSec() + kKnownAnswersIn;
            while (!over() && !answered && nowSec() < until) poll(&(struct pollfd){.fd = fd, .events = POLLIN}, 1, 50);
            silent = !answered && !gone;
        }
        if (confirmed) {
            hand = !ok ? IPDHandFailed : silent ? IPDHandAsks : hostAccepts ? IPDHandDone : hostRefuses ? IPDHandForgotten : IPDHandFailed;
        } else {
            NSString *name = *hostName;
            NSString *codeText = [NSString stringWithFormat:@"%03u %03u", code / 1000, code % 1000];
            __block BOOL userRefuses = NO; // the user's own no, not a question that ran out or went away
            BOOL accepted = hostAccepts;
            if (!known || silent)
                accepted = [self stillWanted:ticket] && [self.delegate respondsToSelector:@selector(ipdClientPairingRequestFrom:code:forgotten:reply:)] &&
                           [self ask:^id(void (^reply)(BOOL)) {
                               return [self.delegate ipdClientPairingRequestFrom:name code:codeText forgotten:known reply:^(BOOL yes) {
                                   userRefuses = !yes;
                                   reply(yes);
                               }];
                           } timeout:110 ticket:ticket over:over];
            accepted = accepted && [self stillWanted:ticket];
            ok = confirm(accepted);

            setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &longWait, sizeof longWait);
            if (ok && !answered && readFully(fd, r, sizeof reply)) openReply();
            BOOL paired = ok && accepted && hostAccepts;
            if (paired && (!known || silent)) {
                pthread_mutex_lock(&_lock);
                paired = [self stillWantedLocked:ticket];
                if (paired) [IPDSecure.shared trustKey:hs name:name];
                pthread_mutex_unlock(&_lock);
            }
            hand = paired ? IPDHandDone : !hostRefuses && !userRefuses ? IPDHandFailed : known ? IPDHandForgotten : IPDHandRefused;
        }
    }
    ipd_wipe(ssk, 32); ipd_wipe(esk, 32);
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &normal, sizeof normal);
    if (hand != IPDHandDone) {
        ipd_cipher_wipe(tx); ipd_cipher_wipe(rx);
        if (hand != IPDHandAsks) [self log:hand == IPDHandForgotten ? @"not connected: the computer does not know this iPad any more" : @"secure handshake failed or declined"];
    }
    return hand;
}

// The session loop: HELLO, then video, audio and control until the connection ends.
- (void)helloPayload:(uint8_t[11])hello {
    wr16(hello, IPD_PROTOCOL_VERSION);
    wr16(hello + 2, _screenWidth);
    wr16(hello + 4, _screenHeight);
    hello[6] = _maxFps;
    // UI language iOS picked for the app: the host sends stats in the same language
    hello[7] = [NSBundle.mainBundle.preferredLocalizations.firstObject hasPrefix:@"ru"] ? 1 : 0;
    // flags: bit 0 — play system audio, bit 1 — Opus decoded here, bit 2 — recovery frames understood,
    // bit 3 — low latency preferred (a smaller stream), bits 3 and 4 — balance (a medium stream)
    hello[8] = (_audioEnabled ? 1 : 0) | 2 | 4 | (_streamMode == IPDStreamLowLatency ? 8 : _streamMode == IPDStreamBalanced ? 8 | 16 : 0);
    hello[9] = _screenScale;
    char machine[32] = ""; // "iPad3,4"
    size_t len = sizeof machine;
    if (sysctlbyname("hw.machine", machine, &len, NULL, 0) != 0) machine[0] = 0;
    machine[sizeof machine - 1] = 0;
    hello[10] = ipd_decoder_level(machine);
}

- (void)serve:(int)fd {
    pthread_mutex_lock(&_keyLock);
    _keyWait.waiting = YES;
    _keyWait.needKeyframe = YES; // a new decoder: no references yet
    pthread_mutex_unlock(&_keyLock);
    _firstShown = NO;
    pthread_mutex_lock(&_decodeLock);
    ipd_layer_reset(&_layerWatch);
    ipd_stall_reset(&_stallWatch);
    pthread_mutex_unlock(&_decodeLock);
    if (_fmt) { CFRelease(_fmt); _fmt = NULL; }
    pthread_mutex_lock(&_lock);
    BOOL secure = _secure;
    pthread_mutex_unlock(&_lock);

    _udpRetryAt = 0; // (HELLO went out as the session became ready)
    if (secure) [self startUdpBeside:fd];
    [self flushPendingLog];
    // the host creates the virtual display and starts capture before it sends anything: allow
    // a longer wait until the first video config. Then a cable silent for 2 s is dead: the host pings it
    // twice a second, also while it makes a display (switch_mirror in session.rs)
    struct timeval setup = {15, 0}, cable = {2, 0}, wifi = {15, 0}; // Wi-Fi drops out for seconds: ride it out
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &setup, sizeof setup);
    BOOL started = NO;
    double audioReportAt = nowSec() + 10; // over the cable: the UDP thread reports audio otherwise

    size_t cap = 1 << 20;
    uint8_t *buf = malloc(cap);
    for (;;) {
        double readFrom = nowSec();
        uint8_t lenb[4];
        if (!readFully(fd, lenb, 4)) { [self logLater:[NSString stringWithFormat:@"session ended: read failed (%s)", strerror(errno)]]; break; }
        uint32_t len = rd32(lenb);
        if (len < 1 || len > (32u << 20)) { [self logLater:[NSString stringWithFormat:@"session ended: bad length %u", len]]; break; }
        if (len > cap) { cap = len; buf = realloc(buf, cap); }
        if (!readFully(fd, buf, len)) { [self logLater:[NSString stringWithFormat:@"session ended: read failed (%s)", strerror(errno)]]; break; }
        double readAt = nowSec();
        if (secure) {
            if (len < 17 || !ipd_cipher_open(&_rx, buf, len)) { [self logLater:@"session ended: decryption failed"]; break; }
            len -= 16;
            double at = nowSec();
            if (at - _lastTcpAt > IPD_TCP_ALIVE_S) _tcpSince = at; // TCP was silent: a new run starts
            _lastTcpAt = at;
        }
        uint8_t type = buf[0];
        const uint8_t *pl = buf + 1;
        size_t plen = len - 1;
        if (type == H2C_UDP_READY) _udpReadyAt = nowSec();
        if (_udpRetryAt > 0 && nowSec() > _udpRetryAt) { // on TCP after a fallback: try UDP again
            _udpRetryAt = 0;
            [self stopUdp];
            [self startUdpBeside:fd];
        }
        if (type == H2C_BUSY) {
            [self logLater:@"session ended: the computer is busy"];
            [self failed:NSLocalizedString(@"The computer is busy with another device.", nil)];
            break;
        }
        if (type == H2C_NOT_ALLOWED) {
            // the computer has no Screen Recording permission: retrying changes nothing until it is granted
            [self logLater:@"session ended: the computer may not record its screen (Screen Recording permission)"];
            dispatch_async(dispatch_get_main_queue(), ^{
                if ([self.delegate respondsToSelector:@selector(ipdClientHostNotAllowed)]) [self.delegate ipdClientHostNotAllowed];
            });
            [self failed:NSLocalizedString(@"The computer does not allow screen recording. On the computer: System Settings → Privacy & Security → Screen Recording → turn on ShowMyScreen Host, then reopen it.", nil)];
            break;
        }
        @autoreleasepool {
            switch (type) {
                case H2C_CONFIG:
                    if (_udpMedia) break; // video comes over UDP now
                    if (!started) { started = YES; setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, secure ? &wifi : &cable, sizeof cable); }
                    pthread_mutex_lock(&_decodeLock);
                    [self handleConfig:pl length:plen];
                    pthread_mutex_unlock(&_decodeLock);
                    break;
                case H2C_FRAME:
                    if (_udpMedia) break;
                    pthread_mutex_lock(&_decodeLock);
                    [self handleFrame:pl length:plen];
                    pthread_mutex_unlock(&_decodeLock);
                    break;
                case H2C_PING: if (plen >= 8) [self send:C2H_PONG payload:pl length:8]; break;
                case H2C_STATS: {
                    NSString *s = [[NSString alloc] initWithBytes:pl length:plen encoding:NSUTF8StringEncoding];
                    dispatch_async(dispatch_get_main_queue(), ^{ [self.delegate ipdClientStats:s ?: @""]; });
                    break;
                }
                case H2C_AUDIO_CONFIG:
                    if (_audioEnabled && plen >= 5) [_audio configureRate:rd32(pl) channels:pl[4] codec:plen >= 6 ? pl[5] : IPD_CODEC_PCM];
                    break;
                case H2C_AUDIO:
                    if (_audioEnabled) [_audio push:pl length:plen];
                    if (!_udpMedia && nowSec() >= audioReportAt) {
                        audioReportAt = nowSec() + 10;
                        NSString *s = _audioEnabled ? [_audio takeStats] : nil;
                        if (s) [self remoteLog:@"audio 10 s: %@; over TCP", s];
                    }
                    break;
                case H2C_AUDIO_STATE:
                    if (plen >= 1) {
                        uint8_t mode = pl[0];
                        dispatch_async(dispatch_get_main_queue(), ^{
                            if ([self.delegate respondsToSelector:@selector(ipdClientAudioMode:)]) [self.delegate ipdClientAudioMode:mode];
                        });
                    }
                    break;
                case H2C_INPUT_LOCK:
                    if (plen >= 1) {
                        uint8_t flags = pl[0];
                        dispatch_async(dispatch_get_main_queue(), ^{
                            if ([self.delegate respondsToSelector:@selector(ipdClientInputLock:)]) [self.delegate ipdClientInputLock:flags];
                        });
                    }
                    break;
                case H2C_STREAM_RATE:
                    if (plen >= 2) {
                        int mbit = pl[0], top = pl[1];
                        NSMutableArray<NSNumber *> *steps = [NSMutableArray array];
                        if (plen >= 5) for (int i = 2; i < 5; i++) [steps addObject:@(pl[i])];
                        else for (NSNumber *s in @[@8, @20, @40]) if (s.intValue <= top) [steps addObject:s]; // a host of 2026-12-22
                        BOOL wifi = secure ? YES : NO;
                        int automatic = plen >= 6 ? pl[5] == 1 : -1;
                        dispatch_async(dispatch_get_main_queue(), ^{
                            if ([self.delegate respondsToSelector:@selector(ipdClientStreamRate:steps:wifi:automatic:)]) [self.delegate ipdClientStreamRate:mbit steps:steps wifi:wifi automatic:automatic];
                        });
                    }
                    break;
                case H2C_DISPLAY_MODE:
                    if (plen >= 1) {
                        uint8_t mode = pl[0];
                        dispatch_async(dispatch_get_main_queue(), ^{
                            if ([self.delegate respondsToSelector:@selector(ipdClientDisplayMode:)]) [self.delegate ipdClientDisplayMode:mode];
                        });
                    }
                    break;
                case H2C_STREAM_MODE: // the host's answer to a stream mode change in the running session
                    if (plen >= 2) {
                        _modeAnswered = YES;
                        if (!pl[1]) { // this host cannot change the size in place: a new session, as before
                            [self logLater:@"stream mode: the host needs a new session"];
                            const NSUInteger session = _session; // this one: the next starts after this thread is done
                            dispatch_async(dispatch_get_main_queue(), ^{ [self restartSession:session]; });
                        }
                    }
                    break;
                case H2C_INPUT_UDP:
                    _shownAt = plen >= 1 && (pl[0] & 1);
                    _udpInput = _udpMedia && _udpHostKnown;
                    break;
                case H2C_SLEEP:
                    if (plen >= 1) {
                        BOOL asleep = pl[0] != 0;
                        dispatch_async(dispatch_get_main_queue(), ^{
                            if ([self.delegate respondsToSelector:@selector(ipdClientHostAsleep:)]) [self.delegate ipdClientHostAsleep:asleep];
                        });
                    }
                    break;
                default: break;
            }
        }
        // over the cable, with sound (a packet every 10 ms, so a longer wait is a pause and not a still screen)
        if (!secure && _audioEnabled) {
            pthread_mutex_lock(&_decodeLock);
            if (started) [self notePause:IPD_STALL_READ from:readFrom to:readAt];
            if (started) [self notePause:IPD_STALL_HANDLE from:readAt to:nowSec()];
            pthread_mutex_unlock(&_decodeLock);
        }
    }
    free(buf);
    [self stopUdp];
    [_audio stop];
}

#pragma mark - UDP media (network sessions; see PROTOCOL.md)

// Reassembly lives in IPDReassembly.c (tested in client/tests); these bridge it to the session.
static void udpDeliver(void *ctx, uint32_t frameId, uint8_t flags, const uint8_t *data, size_t length) {
    [(__bridge IPDClient *)ctx deliverFrame:frameId flags:flags data:data length:length];
}
static void udpNack(void *ctx, uint32_t frameId, const uint16_t *missing, uint16_t count) {
    [(__bridge IPDClient *)ctx sendNack:frameId missing:missing count:count];
}
static void udpKeyframeRequest(void *ctx) {
    [(__bridge IPDClient *)ctx reassemblyWantsKeyframe];
}
static void udpLost(void *ctx) {
    [(__bridge IPDClient *)ctx streamLost];
}
static void udpLog(void *ctx, const char *message) {
    [(__bridge IPDClient *)ctx remoteLog:@"%@", [NSString stringWithUTF8String:message] ?: @"?"]; // %s is not UTF-8
}

- (void)reassemblyWantsKeyframe {
    pthread_mutex_lock(&_keyLock);
    BOOL paused = _paused;
    uint8_t needKey = _keyWait.needKeyframe || !_fmt; // otherwise a recovery frame will do
    pthread_mutex_unlock(&_keyLock);
    if (!paused) [self send:C2H_KEYFRAME_REQ payload:&needKey length:1]; // in the background: asked on return
}

- (void)startUdpBeside:(int)tcp {
    struct sockaddr_storage local;
    socklen_t sl = sizeof local;
    if (getsockname(tcp, (struct sockaddr *)&local, &sl) != 0) return;
    int fd = socket(local.ss_family, SOCK_DGRAM, 0);
    if (fd < 0) return;
    struct sockaddr_storage any = {0};
    any.ss_family = local.ss_family;
    any.ss_len = local.ss_len;
    if (bind(fd, (struct sockaddr *)&any, local.ss_len) != 0) { close(fd); return; }
    int rcv = 1 << 20; // absorb keyframe bursts
    setsockopt(fd, SOL_SOCKET, SO_RCVBUF, &rcv, sizeof rcv);
    struct timeval tv = {0, 20000}; // wake up to send NACKs and drop stale frames
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv);
    sl = sizeof local;
    getsockname(fd, (struct sockaddr *)&local, &sl);
    uint16_t port = socketPort(&local);

    ipd_udp_key(_udpKey, _rx.key);
    pthread_mutex_lock(&_lock);
    uint8_t txKey[32];
    memcpy(txKey, _tx.key, 32);
    pthread_mutex_unlock(&_lock);
    pthread_mutex_lock(&_upLock);
    ipd_udp_key(_upKey, txKey);
    ipd_wipe(txKey, 32);
    // the seq is the nonce and the key is the session's: it starts over with a new session's key only,
    // and goes on when the same session sets UDP up again (after UDP_OFF)
    if (_upFresh) _upSeq = 0;
    _upFresh = NO;
    _txUdpGap = (IPDGapMeter){0}; // the "link 10 s" line measures this run, not the time since the last one
    _udpFd = fd;
    IPDUdpRun *run = [IPDUdpRun new];
    run->done = dispatch_semaphore_create(0);
    _udpRun = run;
    pthread_mutex_unlock(&_upLock);
    _udpHostKnown = NO;
    _udpInput = NO;
    _shownAt = NO;
    _udpReadyAt = 0;
    // video stays on TCP until the host's first datagram: a host that could not set UDP up (no UDP_READY)
    // or a socket that fails must not leave the screen black
    _udpMedia = NO;
    NSThread *t = ipdThread(^{ [self udpLoop:fd run:run]; });
    t.qualityOfService = NSQualityOfServiceUserInteractive;
    t.name = @"ipd.udp";
    [t start];
    uint8_t p[2];
    wr16(p, port);
    [self send:C2H_UDP payload:p length:2];
}

- (void)stopUdp {
    pthread_mutex_lock(&_upLock);
    IPDUdpRun *run = _udpRun;
    _udpRun = nil; // from now on the run cleans up nothing shared (it may outlive the wait below)
    pthread_mutex_unlock(&_upLock);
    if (!run) return;
    run->stop = YES;
    dispatch_semaphore_wait(run->done, dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC));
    _udpMedia = NO;
    _udpInput = NO;
    _udpHostKnown = NO;
    pthread_mutex_lock(&_upLock);
    if (_udpFd >= 0) { _udpFd = -1; ipd_wipe(_upKey, 32); } // the run closes its own socket
    pthread_mutex_unlock(&_upLock);
    ipd_wipe(_udpKey, 32); // (the run copied it as it started)
}

- (void)sendNack:(uint32_t)frameId missing:(const uint16_t *)missing count:(uint16_t)count {
    uint8_t p[6 + 2 * 48];
    uint16_t n = MIN(count, 48); // 0: the whole frame (no datagram of it arrived)
    wr32(p, frameId);
    wr16(p + 4, n);
    for (uint16_t i = 0; i < n; i++) wr16(p + 6 + 2 * i, missing[i]);
    uint8_t up[1 + sizeof p];
    up[0] = IPD_UP_NACK;
    memcpy(up + 1, p, 6 + 2 * n);
    if (!(_udpInput && [self sendUp:up length:7 + 2 * n])) [self send:C2H_NACK payload:p length:6 + 2 * n];
}

- (void)streamLost {
    pthread_mutex_lock(&_keyLock);
    _keyWait.waiting = true;
    pthread_mutex_unlock(&_keyLock);
}

- (void)deliverFrame:(uint32_t)frameId flags:(uint8_t)flags data:(const uint8_t *)d length:(size_t)len {
    pthread_mutex_lock(&_decodeLock);
    [self deliverFrameLocked:frameId flags:flags data:d length:len];
    pthread_mutex_unlock(&_decodeLock);
}

- (void)deliverFrameLocked:(uint32_t)frameId flags:(uint8_t)flags data:(const uint8_t *)d length:(size_t)len {
    if (flags & IPD_FLAG_CONFIG) { // keyframe with SPS/PPS in front
        const uint8_t *sps, *pps;
        size_t spsLen, ppsLen, cfgLen;
        if (!ipd_split_config(d, len, &sps, &spsLen, &pps, &ppsLen, &cfgLen)) return;
        uint8_t *cfg = malloc(4 + cfgLen); // handleConfig wants u16 w · u16 h · sets
        memset(cfg, 0, 4);
        memcpy(cfg + 4, d, cfgLen);
        [self handleConfig:cfg length:4 + cfgLen];
        free(cfg);
        d += cfgLen; len -= cfgLen;
    }
    uint8_t *frame = malloc(5 + len); // handleFrame wants u32 frame_id · u8 flags · AVCC
    wr32(frame, frameId);
    frame[4] = flags & (IPD_FLAG_KEY | IPD_FLAG_RECOVERY);
    memcpy(frame + 5, d, len);
    [self handleFrame:frame length:5 + len];
    free(frame);
}

- (void)udpLoop:(int)fd run:(IPDUdpRun *)run {
    IPDReasm *reasm = ipd_reasm_new((IPDReasmSink){(__bridge void *)self, udpDeliver, udpNack, udpKeyframeRequest, udpLost, udpLog}, nowSec());
    uint8_t key[32];
    memcpy(key, _udpKey, 32);
    uint8_t dg[2048];
    BOOL haveAudio = NO, anything = NO, fellBack = NO;
    double lastDatagram = 0;
    IPDGapMeter rxGap = {0};
    double lastUpProbe = 0;
    double linkReportAt = nowSec() + 10;
    uint32_t lastAudio = 0, audioLate = 0, audioGaps = 0, audioMissing = 0;
    double audioReportAt = nowSec() + 10;

    while (!run->stop) {
        struct sockaddr_storage from;
        socklen_t fromLen = sizeof from;
        ssize_t n = recvfrom(fd, dg, sizeof dg, 0, (struct sockaddr *)&from, &fromLen);
        double t = nowSec();
        uint8_t *b; size_t bl;
        if (n > 0 && ipd_open_datagram(key, dg, (size_t)n, &b, &bl)) {
            if (!_udpHostKnown) { // where input goes: the port the host's media comes from
                memcpy(&_udpHost, &from, sizeof from);
                _udpHost.ss_len = (uint8_t)fromLen;
                _udpHostKnown = YES;
            }
            if (!anything && !run->stop) _udpMedia = YES; // the host's first datagram: from now on the TCP reader ignores video
            anything = YES;
            lastDatagram = t;
            ipd_gap_note(&rxGap, t);
            if (bl > 5 && b[0] == IPD_UDP_AUDIO) { // audio: play in order, skip duplicates and late ones
                uint32_t seq = rd32(b + 1);
                if (haveAudio && (int32_t)(seq - lastAudio) <= 0) audioLate++; // overtaken or repeated
                if (!haveAudio || (int32_t)(seq - lastAudio) > 0) {
                    int32_t gap = haveAudio ? (int32_t)(seq - lastAudio) - 1 : 0;
                    if (gap > 0) { audioGaps++; audioMissing += (uint32_t)gap; }
                    if (_audioEnabled && gap > 0 && gap <= 5) [_audio pushLost:gap]; // a longer gap: let it underrun
                    haveAudio = YES; lastAudio = seq;
                    if (_audioEnabled) [_audio push:b + 5 length:bl - 5];
                }
            } else {
                ipd_reasm_datagram(reasm, b, bl, t);
            }
        } else if (n < 0 && errno != EAGAIN && errno != EWOULDBLOCK && errno != EINTR) {
            [self remoteLog:@"UDP socket failed (%s) — back to TCP, retrying in 15 s", strerror(errno)];
            fellBack = YES;
            break;
        }

        if (!anything) {
            // the host may need seconds to set up capture: count from its UDP_READY, not from HELLO
            double ready = _udpReadyAt;
            if (ready > 0 && t - ready > 2.0) { // nothing ever arrived (firewall?): back to TCP
                [self remoteLog:@"no UDP from the host — back to TCP, retrying in 15 s"];
                fellBack = YES;
                break;
            }
            continue;
        }
        // prove the way up so the host says INPUT_UDP even if nobody touches the screen: without it every
        // acknowledgement went over TCP, which a lost packet can silence for many seconds (2026-12-20 06:19)
        if (ipd_up_probe_due(t, lastUpProbe, _udpInput)) {
            uint8_t probe = IPD_UP_PROBE;
            if ([self sendUp:&probe length:1]) lastUpProbe = t;
        }
        if (ipd_udp_gone(t, lastDatagram, _lastTcpAt, _tcpSince)) { // stopped mid-session while TCP goes on: back to TCP
            [self remoteLog:@"UDP stopped (nothing for %.0f s while TCP still arrives) — back to TCP, retrying in 15 s", t - lastDatagram];
            fellBack = YES;
            break;
        }
        ipd_reasm_tick(reasm, t);
        if (t >= linkReportAt) { // did the iPad stop receiving, or only sending? (the host holds video after 2 s without a word)
            linkReportAt = t + 10;
            pthread_mutex_lock(&_upLock);
            double txUdp = ipd_gap_take(&_txUdpGap, t);
            pthread_mutex_unlock(&_upLock);
            // never wait for _lock here: a write stuck in TCP holds it for up to 5 s, and this thread must go on
            // receiving
            NSString *tcp = @"busy writing";
            if (pthread_mutex_trylock(&_lock) == 0) {
                tcp = [NSString stringWithFormat:@"%.0f ms", ipd_gap_take(&_txTcpGap, t) * 1000];
                pthread_mutex_unlock(&_lock);
            }
            [self remoteLog:@"link 10 s: longest without a datagram from the host %.0f ms; without sending: UDP %.0f ms, TCP %@",
                            ipd_gap_take(&rxGap, t) * 1000, txUdp * 1000, tcp];
        }
        if (t >= audioReportAt) { // audio diagnostics for the host log
            audioReportAt = t + 10;
            NSString *s = _audioEnabled ? [_audio takeStats] : nil;
            if (s) [self remoteLog:@"audio 10 s: %@; network: %u gaps (%u packets missing), %u late", s, audioGaps, audioMissing, audioLate];
            audioLate = audioGaps = audioMissing = 0;
        }
    }
    ipd_reasm_free(reasm);
    ipd_wipe(key, 32);
    // shared state is cleaned up only by the current run: one stopped late must not undo a newer one's
    pthread_mutex_lock(&_upLock);
    BOOL current = _udpRun == run;
    if (current) {
        _udpRun = nil;
        _udpFd = -1;
        ipd_wipe(_upKey, 32);
    }
    pthread_mutex_unlock(&_upLock);
    if (current) {
        _udpInput = NO; // moves, acknowledgements and NACKs back to TCP
        _udpHostKnown = NO;
        if (fellBack) { // the host sends video over TCP again (with a keyframe) once it hears UDP_OFF
            _udpMedia = NO;
            _udpRetryAt = nowSec() + 15;
            [self send:C2H_UDP_OFF payload:NULL length:0];
        }
    }
    close(fd);
    dispatch_semaphore_signal(run->done);
}

- (void)handleConfig:(const uint8_t *)p length:(size_t)n {
    if (n < 6) return;
    size_t spsLen = rd16(p + 4);
    if (n < 6 + spsLen + 2) return;
    const uint8_t *sps = p + 6;
    size_t ppsLen = rd16(p + 6 + spsLen);
    if (n < 8 + spsLen + ppsLen) return;
    const uint8_t *pps = p + 8 + spsLen;
    const uint8_t *sets[2] = {sps, pps};
    size_t sizes[2] = {spsLen, ppsLen};
    CMVideoFormatDescriptionRef fmt = NULL;
    OSStatus st = CMVideoFormatDescriptionCreateFromH264ParameterSets(NULL, 2, sets, sizes, 4, &fmt);
    if (st != noErr) { NSLog(@"ipd: format description error %d", (int)st); return; }
    if (_fmt) CFRelease(_fmt);
    _fmt = fmt;
    NSLog(@"ipd: video %ux%u", rd16(p), rd16(p + 2));
}

// Under _decodeLock.
- (void)notePause:(IPDStallKind)kind from:(double)from to:(double)to {
    char line[240];
    if (ipd_stall_note(&_stallWatch, kind, to - from, to, line, sizeof line)) [self remoteLog:@"%s", line];
}

- (void)handleFrame:(const uint8_t *)p length:(size_t)n {
    if (n < 5) return;
    uint32_t frameId = rd32(p);
    uint8_t flags = p[4];
    const uint8_t *data = p + 5;
    size_t len = n - 5;

    pthread_mutex_lock(&_keyLock);
    if (_paused) { pthread_mutex_unlock(&_keyLock); return; } // the layer fails if fed in the background
    if (_layer.status == AVQueuedSampleBufferRenderingStatusFailed) {
        [self remoteLog:@"display layer failed: %@", _layer.error.localizedDescription];
        [_layer flush];
        _keyWait.waiting = true;
        _keyWait.needKeyframe = true; // flushed: the references are gone
    }
    bool request = false;
    bool decode = ipd_keywait_frame(&_keyWait, _fmt != NULL, flags, nowSec(), &request);
    uint8_t needKey = _keyWait.needKeyframe || !_fmt;
    pthread_mutex_unlock(&_keyLock);
    if (request) [self send:C2H_KEYFRAME_REQ payload:&needKey length:1];
    if (!decode) return;

    CMBlockBufferRef bb = NULL;
    if (CMBlockBufferCreateWithMemoryBlock(NULL, NULL, len, NULL, NULL, 0, len, kCMBlockBufferAssureMemoryNowFlag, &bb) != noErr) return;
    CMBlockBufferReplaceDataBytes(data, bb, 0, len);
    CMSampleBufferRef sb = NULL;
    size_t sampleSize = len;
    OSStatus st = CMSampleBufferCreate(NULL, bb, true, NULL, NULL, _fmt, 1, 0, NULL, 1, &sampleSize, &sb);
    CFRelease(bb);
    if (st != noErr) return;
    CFArrayRef atts = CMSampleBufferGetSampleAttachmentsArray(sb, true);
    CFMutableDictionaryRef d = (CFMutableDictionaryRef)CFArrayGetValueAtIndex(atts, 0);
    CFDictionarySetValue(d, kCMSampleAttachmentKey_DisplayImmediately, kCFBooleanTrue);
    // R4 033, observing first: frames piling up in the layer (its decoder falling behind) show here
    char watchLine[160];
    if (ipd_layer_note(&_layerWatch, nowSec(), _layer.readyForMoreMediaData, watchLine, sizeof watchLine)) [self remoteLog:@"%s", watchLine];
    double layerFrom = nowSec();
    [_layer enqueueSampleBuffer:sb];
    [self notePause:IPD_STALL_LAYER from:layerFrom to:nowSec()];
    CFRelease(sb);

    // the frame id and when it went to the display, on our clock: the host matches it to the touch the frame
    // shows (sent with the same clock) to time the whole way, touch → frame on the iPad
    uint8_t ack[8];
    wr32(ack, frameId);
    wr32(ack + 4, clientMs());
    if (!_firstShown) { _firstShown = YES; NSLog(@"ipd: first frame shown"); }
    uint8_t up[9] = {_shownAt ? IPD_UP_SHOWN_AT : IPD_UP_SHOWN};
    memcpy(up + 1, ack, 8);
    if (!(_udpInput && [self sendUp:up length:_shownAt ? 9 : 5])) [self send:C2H_FRAME_SHOWN payload:ack length:8];
}
@end
