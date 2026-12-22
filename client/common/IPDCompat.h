// Blocks for timers and threads as iOS 10 has them, for iOS 9 too.
#import <Foundation/Foundation.h>

// Scheduled on this thread's run loop. Holds the block (not its target) until it is invalidated or has fired.
NSTimer *ipdTimer(NSTimeInterval seconds, BOOL repeats, void (^block)(void));
// Not started yet: set the name and the quality of service, then -start.
NSThread *ipdThread(void (^block)(void));
