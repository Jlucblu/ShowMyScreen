// "Disconnect" in the computer's menu (ENDED), over a stand-in cable: the app hears it before the session's end, and the
// computer may come again at once (after a Disconnect on the iPad the cable's next dial is refused).
#import "IPDClient.h"
#include <arpa/inet.h>
#include <sys/socket.h>
#include <unistd.h>

static int failed;
#define CHECK(c) do { if (!(c)) { printf("FAIL  %s:%d %s\n", __FILE__, __LINE__, #c); failed = 1; } } while (0)

@interface Screen : NSObject <IPDClientDelegate>
@property (strong) NSMutableArray<NSString *> *said;
@end
@implementation Screen
- (void)ipdClientStatusChanged:(NSString *)status { [self.said addObject:status.length ? @"idle" : @"on"]; }
- (void)ipdClientStats:(NSString *)stats {}
- (void)ipdClientConnectFailed:(NSString *)reason { [self.said addObject:@"failed"]; }
- (void)ipdClientEndedByHost { [self.said addObject:@"ended"]; }
@end

static BOOL readAll(int fd, void *p, size_t n) {
    for (size_t at = 0; at < n;) {
        ssize_t r = read(fd, (uint8_t *)p + at, n - at);
        if (r <= 0) return NO;
        at += r;
    }
    return YES;
}

static int next(int fd) { // the type of the next message, -1: closed
    uint32_t len;
    uint8_t buf[4096];
    if (!readAll(fd, &len, 4) || (len = ntohl(len)) > sizeof buf || !readAll(fd, buf, len)) return -1;
    return buf[0];
}

static void say(int fd, uint8_t type, const void *p, uint32_t n) {
    uint8_t m[128];
    uint32_t be = htonl(n + 1);
    memcpy(m, &be, 4);
    m[4] = type;
    if (n) memcpy(m + 5, p, n);
    write(fd, m, n + 5);
}

static void spin(double s) { [NSRunLoop.mainRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:s]]; }

static int dial(uint16_t port) { // the cable: IDENTITY both ways, then HELLO; -1: refused
    struct sockaddr_in a = {.sin_len = sizeof a, .sin_family = AF_INET, .sin_port = htons(port), .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    int fd = socket(AF_INET, SOCK_STREAM, 0);
    struct timeval tv = {3, 0};
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv);
    uint8_t me[35] = {7};
    memcpy(me + 32, "Mac", 3);
    if (connect(fd, (struct sockaddr *)&a, sizeof a) != 0 || next(fd) != 0x13) return -1;
    say(fd, 0x93, me, sizeof me);
    return next(fd) == 0x01 ? fd : -1;
}

int main(void) {
    @autoreleasepool {
        signal(SIGPIPE, SIG_IGN);
        const uint16_t port = 47000 + getpid() % 700;
        Screen *s = [Screen new];
        s.said = [NSMutableArray array];
        IPDClient *c = [[IPDClient alloc] initWithLayer:nil port:port loopbackOnly:YES];
        c.delegate = s;
        [c start];
        spin(0.5);
        for (int again = 0; again < 2; again++) {
            [s.said removeAllObjects];
            int fd = dial(port);
            CHECK(fd >= 0);
            spin(0.3);
            CHECK(c.connected && [s.said.lastObject isEqual:@"on"]);
            [s.said removeAllObjects];
            say(fd, 0x95, NULL, 0);
            while (next(fd) >= 0) {} // the client closes it
            spin(0.5);
            CHECK(!c.connected);
            CHECK([s.said isEqual:(@[@"ended", @"idle"])]);
            if (failed) printf("said: %s\n", [s.said componentsJoinedByString:@" "].UTF8String);
            close(fd);
        }
        puts(failed ? "ended: FAILED" : "ended: all passed");
    }
    return failed;
}
