// A computer that has forgotten this iPad, against the client's own handshake: a stand-in host on 127.0.0.1 (outgoing
// connections are encrypted there too). Works in this tool's own defaults and cleans up.
#import "IPDClient.h"
#import "IPDSecure.h"
#include <arpa/inet.h>
#include <poll.h>
#include <pthread.h>
#include <sys/socket.h>
#include <unistd.h>

static int failed;
#define CHECK(c) do { if (!(c)) { printf("FAIL  %s:%d %s\n", __FILE__, __LINE__, #c); failed = 1; } } while (0)

typedef enum {
    Knows,   // confirms at once
    Forgot,  // asks its user, who presses Pair once the iPad has said yes on a connection that stays
    Quiet,   // forgot it a moment ago: a yes within a second is refused without a question, else as Forgot
    Declines, // asks its user, who says no
    HangsUp, // goes away while it asks
    Garbles, // answers with something that is not its own
} Mood;

static Mood mood;
static int listener;
static uint16_t port;
static uint8_t hostSecret[32], hostKey[32];
static _Atomic int connections, hostAsked;

static BOOL readAll(int fd, void *p, size_t n) {
    for (size_t at = 0; at < n;) {
        ssize_t r = read(fd, (uint8_t *)p + at, n - at);
        if (r <= 0) return NO;
        at += r;
    }
    return YES;
}

static size_t readClear(int fd, uint8_t *buf) { // type · payload
    uint32_t len;
    if (!readAll(fd, &len, 4) || (len = ntohl(len)) > 512 || !readAll(fd, buf, len)) return 0;
    return len;
}

static void sendClear(int fd, uint8_t type, const void *p, uint32_t n) {
    uint8_t m[512];
    uint32_t be = htonl(n + 1);
    memcpy(m, &be, 4);
    m[4] = type;
    memcpy(m + 5, p, n);
    write(fd, m, n + 5);
}

static BOOL comes(int fd, int ms) { return poll(&(struct pollfd){.fd = fd, .events = POLLIN}, 1, ms) == 1; }

static void serve(int fd) {
    uint8_t hello[512], nonce[512], eph[32], ephSecret[32], nh[32], out[128];
    if (readClear(fd, hello) < 66) return;
    arc4random_buf(ephSecret, 32);
    arc4random_buf(nh, 32);
    ipd_x25519_public(eph, ephSecret);
    out[0] = 1;
    memcpy(out + 1, hostKey, 32);
    memcpy(out + 33, eph, 32);
    ipd_blake2b(out + 65, 32, nh, 32);
    memcpy(out + 97, "Mac", 3);
    sendClear(fd, 0x90, out, 100);
    if (readClear(fd, nonce) != 33) return;
    sendClear(fd, 0x91, nh, 32);

    uint8_t t[14 + 32 * 10], *p = t + 14, k[64];
    const uint8_t *cs = hello + 2, *ce = hello + 34, *parts[] = {cs, ce, hostKey, eph, nonce + 1, nh};
    memcpy(t, "ipad-display/1", 14);
    for (int i = 0; i < 6; i++, p += 32) memcpy(p, parts[i], 32);
    ipd_x25519(p, ephSecret, ce);
    ipd_x25519(p + 32, hostSecret, cs);
    ipd_x25519(p + 64, hostSecret, ce);
    ipd_x25519(p + 96, ephSecret, cs);
    ipd_blake2b(k, 64, t, sizeof t);
    IPDCipher rx, tx;
    ipd_cipher_init(&rx, k);
    ipd_cipher_init(&tx, k + 32);

    void (^answer)(BOOL) = ^(BOOL yes) {
        uint8_t m[22] = {0, 0, 0, 18, 0x92, yes};
        IPDCipher c = tx;
        ipd_cipher_seal(&c, m + 4, 2);
        if (mood == Garbles) m[10] ^= 1;
        write(fd, m, sizeof m);
    };
    BOOL (^theyAgree)(void) = ^BOOL {
        uint8_t theirs[22];
        IPDCipher c = rx;
        return readAll(fd, theirs, 22) && ipd_cipher_open(&c, theirs + 4, 18) && theirs[4] == 0x12 && theirs[5] == 1;
    };
    if (mood == Knows) { answer(YES); if (theyAgree()) comes(fd, 300); return; }
    if (mood == Garbles) { answer(NO); comes(fd, 300); return; }
    if (mood == Quiet && comes(fd, 1000)) { answer(NO); comes(fd, 300); return; }
    hostAsked++;
    if (mood == HangsUp) { usleep(1500 * 1000); return; }
    if (mood == Declines) { usleep(1500 * 1000); answer(NO); comes(fd, 300); return; }
    if (!theyAgree()) { answer(NO); return; }
    if (comes(fd, 2500)) return; // hung up: the question here is over
    answer(YES);
    comes(fd, 300);
}

static void *acceptLoop(void *x) {
    for (;;) {
        int fd = accept(listener, NULL, NULL);
        if (fd < 0) return NULL;
        connections++;
        @autoreleasepool { serve(fd); }
        close(fd);
    }
}

@interface Screen : NSObject <IPDClientDelegate>
@property int asked, askedForgotten, refused, connected;
@property BOOL says; // the user's answer to the code
@property BOOL silent; // the user is away
@property (copy) NSString *failure, *refusedKey;
@end
@implementation Screen
- (void)ipdClientStatusChanged:(NSString *)status {}
- (void)ipdClientStats:(NSString *)stats {}
- (void)ipdClientConnectedTo:(NSString *)host usb:(BOOL)usb { self.connected++; }
- (void)ipdClientConnectFailed:(NSString *)reason { self.failure = reason; }
- (void)ipdClientPairingRefusedBy:(NSString *)host key:(NSString *)key { self.refused++; self.refusedKey = key; }
- (id)ipdClientPairingRequestFrom:(NSString *)host code:(NSString *)code forgotten:(BOOL)forgotten reply:(void (^)(BOOL))reply {
    self.asked++;
    self.askedForgotten += forgotten;
    if (!self.silent) dispatch_async(dispatch_get_main_queue(), ^{ reply(self.says); });
    return self;
}
@end

static Screen *run(Mood m, BOOL known, BOOL byUser, BOOL says, BOOL silent, double seconds) {
    [NSUserDefaults.standardUserDefaults removeObjectForKey:@"ipd.trustedHosts"];
    if (known) [IPDSecure.shared trustKey:hostKey name:@"Mac"];
    mood = m;
    connections = hostAsked = 0;
    Screen *s = [Screen new];
    s.says = says;
    s.silent = silent;
    IPDClient *c = [[IPDClient alloc] initWithLayer:nil port:0 loopbackOnly:YES];
    c.delegate = s;
    [c connectToHost:@"127.0.0.1" port:port byUser:byUser];
    NSDate *until = [NSDate dateWithTimeIntervalSinceNow:seconds];
    while (until.timeIntervalSinceNow > 0 && !s.connected && !s.failure) [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.02]];
    [c disconnect];
    [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.6]];
    return s;
}

static BOOL trusted(void) { return [IPDSecure.shared trustedNameForKey:hostKey] != nil; }

int main(void) {
    @autoreleasepool {
        signal(SIGPIPE, SIG_IGN);
        arc4random_buf(hostSecret, 32);
        ipd_x25519_public(hostKey, hostSecret);
        listener = socket(AF_INET, SOCK_STREAM, 0);
        struct sockaddr_in a = {.sin_len = sizeof a, .sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
        socklen_t al = sizeof a;
        CHECK(bind(listener, (struct sockaddr *)&a, al) == 0 && listen(listener, 4) == 0 && getsockname(listener, (struct sockaddr *)&a, &al) == 0);
        port = ntohs(a.sin_port);
        pthread_t t;
        pthread_create(&t, NULL, acceptLoop, NULL);

        for (int byUser = 0; byUser < 2; byUser++) { // a computer that knows the iPad: nobody is asked
            Screen *s = run(Knows, YES, byUser, NO, NO, 5);
            CHECK(s.connected == 1 && !s.asked && !s.refused && connections == 1);
        }
        for (int byUser = 0; byUser < 2; byUser++) { // forgotten: the code is asked for, an automatic return hangs up first
            Screen *s = run(Forgot, YES, byUser, YES, NO, 10);
            CHECK(s.connected == 1 && s.asked == 1 && s.askedForgotten == 1 && !s.refused && trusted());
            CHECK(connections == (byUser ? 1 : 2));
        }
        for (int byUser = 0; byUser < 2; byUser++) { // and the iPad's user says no
            Screen *s = run(Forgot, YES, byUser, NO, NO, 10);
            CHECK(!s.connected && s.asked == 1 && s.refused == 1 && s.refusedKey.length == 64 && [s.failure containsString:@"forgotten"]);
        }
        { // just forgotten there: an automatic return learns it without a question on either side
            Screen *s = run(Quiet, YES, NO, YES, NO, 5);
            CHECK(!s.connected && !s.asked && !hostAsked && connections == 1 && s.refused == 1 && [s.failure containsString:@"forgotten"]);
            s = run(Quiet, YES, YES, YES, NO, 10); // a pick may pair again at once
            CHECK(s.connected == 1 && s.askedForgotten == 1 && hostAsked == 1);
        }
        { // the computer's user says no while the code is being typed
            Screen *s = run(Declines, YES, YES, YES, YES, 5);
            CHECK(s.asked == 1 && s.refused == 1 && [s.failure containsString:@"forgotten"]);
        }
        { // a lost connection or a forged answer says nothing about the pairing
            Screen *s = run(HangsUp, YES, YES, YES, YES, 5);
            CHECK(s.asked == 1 && !s.refused && s.failure && ![s.failure containsString:@"forgotten"]);
            for (int byUser = 0; byUser < 2; byUser++) {
                s = run(Garbles, YES, byUser, YES, NO, 2);
                CHECK(!s.connected && !s.asked && !s.refused);
            }
        }
        { // a new computer, as before
            Screen *s = run(Forgot, NO, YES, YES, NO, 10);
            CHECK(s.connected == 1 && s.asked == 1 && !s.askedForgotten && trusted());
            s = run(Forgot, NO, YES, NO, NO, 10);
            CHECK(!s.connected && s.refused == 1 && !trusted() && ![s.failure containsString:@"forgotten"]);
        }
        [NSUserDefaults.standardUserDefaults removeObjectForKey:@"ipd.trustedHosts"];
        puts(failed ? "forgotten: FAILED" : "forgotten: all passed");
    }
    return failed;
}
