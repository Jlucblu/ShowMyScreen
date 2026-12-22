// Turns touches into mouse events:
//   tap — left click (double tap — double click), finger drag — drag,
//   long press — hold the left button (until lifted; moving drags), two-finger tap — right click,
//   two-finger pan — scrolling with inertia, two-finger pinch — onPinch, three-finger tap — onThreeFingerTap, three-finger hold — onThreeFingerHold, three-finger swipe — onThreeFingerSwipe.
// As a trackpad (trackpad = YES) one finger moves the computer's cursor from where it is, with acceleration;
//   taps and the two-finger tap click where the cursor is, a tap then at once a move drags (selects text), as does a long press then a move.
#import <UIKit/UIKit.h>
#import "IPDClient.h"

@interface IPDTouchMouse : NSObject
- (instancetype)initWithView:(UIView *)view client:(IPDClient *)client;
@property (nonatomic, copy) void (^onThreeFingerTap)(void);
@property (nonatomic) BOOL trackpad;
// Trackpad pointer speed, 0 slowest … 1 fastest (the menu's slider, as "Tracking speed" on a Mac); 0.5 by default.
@property (nonatomic) float pointerSpeed;
// where: the fingers' centroid in the view's superview (screen points) — the panel opens at the nearest edge
@property (nonatomic, copy) void (^onThreeFingerHold)(CGPoint where);
// A three-finger swipe: dx, dy is the dominant direction (-1, 0 or 1 each; one of them is 0).
@property (nonatomic, copy) void (^onThreeFingerSwipe)(int dx, int dy);
// A two-finger pinch (the spread changed before the fingers moved together): phase 1 began (with where it
// started), 2 changed, 3 ended. centroid and spread are in the view's superview (screen points, not zoomed):
// the zoomed picture is the view itself. No scroll or click is sent for it.
@property (nonatomic, copy) void (^onPinch)(int phase, CGPoint centroid, CGFloat spread);
- (void)touchesBegan:(NSSet<UITouch *> *)touches;
// Where the last touch began (view coordinates): the keyboard keeps that spot visible.
@property (nonatomic, readonly) CGPoint lastTouch;
- (void)touchesMoved:(NSSet<UITouch *> *)touches;
- (void)touchesEnded:(NSSet<UITouch *> *)touches;
- (void)touchesCancelled:(NSSet<UITouch *> *)touches;
@end
