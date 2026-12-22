// Timers and threads with blocks (common/IPDCompat.m).
#import "IPDCompat.h"

static int failures;
#define CHECK(c) do { if (!(c)) { printf("FAIL  %s:%d  %s\n", __FILE__, __LINE__, #c); failures++; } } while (0)

static void spin(double s) { [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:s]]; }

int main(void) {
    __block int once = 0, many = 0;
    __weak NSObject *held;
    __weak NSObject *heldByThread;
    @autoreleasepool {
        NSObject *o = [NSObject new];
        held = o;
        NSTimer *a = ipdTimer(0.02, NO, ^{ once++; });
        NSTimer *b = ipdTimer(0.02, YES, ^{ many += o != nil; });
        spin(0.3);
        CHECK(once == 1 && !a.valid);
        CHECK(many > 3 && b.valid);
        [b invalidate];
    }
    int then = many;
    spin(0.1);
    CHECK(many == then); // invalidated: silent, and its block is gone
    CHECK(held == nil);

    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    __block BOOL main = YES;
    __block NSQualityOfService qos = NSQualityOfServiceDefault;
    @autoreleasepool {
        NSObject *o = [NSObject new];
        heldByThread = o;
        NSThread *t = ipdThread(^{
            main = NSThread.isMainThread || !o;
            qos = NSThread.currentThread.qualityOfService;
            dispatch_semaphore_signal(done);
        });
        t.qualityOfService = NSQualityOfServiceUserInteractive;
        CHECK(!t.executing);
        [t start];
    }
    CHECK(dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC)) == 0);
    CHECK(!main && qos == NSQualityOfServiceUserInteractive);
    for (int i = 0; i < 100 && heldByThread; i++) usleep(10000);
    CHECK(heldByThread == nil); // the ended thread keeps nothing
    if (!failures) printf("compat: all passed\n");
    return failures != 0;
}
