#import "IPDCompat.h"

@interface IPDBlockRunner : NSObject
@end
@implementation IPDBlockRunner
+ (void)fire:(NSTimer *)timer {
    ((void (^)(void))timer.userInfo)();
}
+ (void)run:(void (^)(void))block {
    @autoreleasepool { block(); }
}
@end

NSTimer *ipdTimer(NSTimeInterval seconds, BOOL repeats, void (^block)(void)) {
    return [NSTimer scheduledTimerWithTimeInterval:seconds target:IPDBlockRunner.class selector:@selector(fire:) userInfo:[block copy] repeats:repeats];
}

NSThread *ipdThread(void (^block)(void)) {
    return [[NSThread alloc] initWithTarget:IPDBlockRunner.class selector:@selector(run:) object:[block copy]];
}
