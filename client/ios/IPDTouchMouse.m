#import "IPDTouchMouse.h"
#import <QuartzCore/QuartzCore.h>
#import "IPDInput.h"

typedef NS_ENUM(int, TMState) {
    TMIdle,     // no fingers
    TMPending,  // one finger down: waiting to see if it is a tap, drag or long press
    TMDrag,     // left button held, finger is dragging
    TMGlide,    // trackpad: one finger moves the cursor, no button held
    TMTwo,      // two fingers: scroll or right click
    TMThree,    // three fingers: maybe a tap (switches the audio output)
    TMPinch,    // two fingers pinching: zooms the iPad's picture (onPinch)
    TMDone,     // gesture already handled (long press, 3+ fingers) — wait for all fingers to lift
};

static const CGFloat kSlop = 10;              // pt: moving further means it is not a tap
static const NSTimeInterval kLongPress = 0.45;
static const NSTimeInterval kTwoTapMax = 0.3;
static const CGFloat kDoubleTapSpread = 45; // pt: two "fingers" this close are one finger tapping twice
static const NSTimeInterval kThreeTapMax = 0.5;
static const NSTimeInterval kThreeHold = 0.8;
static const CGFloat kSwipeDistance = 60; // pt the three fingers travel for a swipe
static const CGFloat kInertiaMin = 120;       // pt/s: slower means no inertia
static const CGFloat kInertiaStop = 15;
static const CGFloat kPinchSpread = 12; // pt the spread changes, before the fingers move kSlop together, for a pinch

@implementation IPDTouchMouse {
    __weak UIView *_view;
    __weak IPDClient *_client;
    TMState _state;
    NSMutableSet<UITouch *> *_touches;
    UITouch *_primary;
    CGPoint _start, _last;
    NSTimer *_longTimer;
    // two fingers
    NSTimeInterval _twoStart;
    CGPoint _twoStartC, _lastC;
    CGFloat _twoSpread; // distance between the two fingers when the second landed
    BOOL _twoMoved;
    NSTimeInterval _threeStart;
    CGPoint _threeStartC;
    BOOL _threeMoved;   // the fingers moved: not a tap, whatever comes next
    CGPoint _vel;          // pt/s, smoothed
    NSTimeInterval _lastMoveT;
    CADisplayLink *_inertia;
    CFTimeInterval _inertiaT;
    BOOL _scrolling;      // a two-finger scroll began (the host was told: phase "began")
    BOOL _momentumSent;   // the inertia sent its first step (phase "momentum began")
    CGPoint _twoStartS;   // pinch: centroid and spread in screen points (the view itself may be zoomed)
    CGFloat _twoSpreadS;
    NSUInteger _lastN;    // fingers behind _lastC: when the count changes, the centroid jumps — no scroll
    CGPoint _lastS;       // the screen centroid at the same moment
    IPDTapDrag _tap;      // trackpad: a tap whose release waits for a drag
    NSTimer *_tapTimer;
    IPDPointerSpeed _glide; // trackpad: the finger's smoothed speed, for the acceleration
}

- (instancetype)initWithView:(UIView *)view client:(IPDClient *)client {
    if ((self = [super init])) {
        _view = view;
        _client = client;
        _touches = [NSMutableSet set];
        _pointerSpeed = 0.5f;
        ipd_pointer_speed_reset(&_glide);
    }
    return self;
}

#pragma mark - sending

- (void)pointer:(IPDPointerAction)a button:(IPDMouseButton)b at:(CGPoint)p {
    CGSize s = _view.bounds.size;
    if (s.width <= 0 || s.height <= 0) return;
    [_client sendPointer:a button:b x:p.x / s.width y:p.y / s.height];
}

// Trackpad: the finger moved by d (view points). The cursor goes as far in fractions of the screen times a
// gain that grows smoothly with the finger's speed, as a Mac's trackpad (ipd_pointer_gain; the menu's pointer
// speed shapes it). Before: the scroll's gain (a ramp up to 3×) overshot, a fixed 1.5× sped up too soon and
// 1:1 was slow over long ways (2026-12-21).
- (void)glideBy:(CGPoint)d {
    CGSize s = _view.bounds.size;
    if (s.width <= 0 || s.height <= 0) return;
    float v = ipd_pointer_speed_step(&_glide, CACurrentMediaTime(), (float)d.x, (float)d.y);
    CGFloat g = ipd_pointer_gain(v, _pointerSpeed);
    [_client sendPointerRel:IPDPointerMove button:IPDMouseLeft dx:d.x * g / s.width dy:d.y * g / s.height];
}

- (void)click:(IPDMouseButton)b at:(CGPoint)p {
    if (_trackpad) { // where the cursor is, not under the finger
        [_client sendPointerRel:IPDPointerDown button:b dx:0 dy:0];
        [_client sendPointerRel:IPDPointerUp button:b dx:0 dy:0];
        return;
    }
    [self pointer:IPDPointerMove button:b at:p];
    [self pointer:IPDPointerDown button:b at:p];
    [self pointer:IPDPointerUp button:b at:p];
}

// Trackpad: a tap and what follows it (IPDInput.h)
- (void)sendTap:(IPDTapSend)s {
    if (s == IPDTapUp || s == IPDTapUpDown) [_client sendPointerRel:IPDPointerUp button:IPDMouseLeft dx:0 dy:0];
    if (s == IPDTapDown || s == IPDTapUpDown) [_client sendPointerRel:IPDPointerDown button:IPDMouseLeft dx:0 dy:0];
}

- (void)releaseTap {
    [_tapTimer invalidate]; _tapTimer = nil;
    [self sendTap:ipd_tap_release(&_tap)];
}

- (void)tapped {
    [self sendTap:ipd_tap_tapped(&_tap)];
    [_tapTimer invalidate];
    _tapTimer = [NSTimer scheduledTimerWithTimeInterval:IPD_TAP_HOLD target:self selector:@selector(releaseTap) userInfo:nil repeats:NO];
}

// phase: 1 began, 2 changed, 3 ended, 4 momentum began, 5 momentum, 6 momentum ended (as a trackpad
// reports a scroll: the computer then scrolls in proportion instead of accelerating it as a wheel)
- (void)scrollBy:(CGPoint)d phase:(uint8_t)phase {
    CGSize s = _view.bounds.size;
    if (s.width <= 0 || s.height <= 0) return;
    [_client sendScrollX:d.x / s.width y:d.y / s.height phase:phase];
}

// the fingers lifted, or the gesture turned into another one: the scroll ends
- (void)endScroll {
    if (!_scrolling) return;
    _scrolling = NO;
    [self scrollBy:CGPointZero phase:3];
}

- (CGPoint)loc:(UITouch *)t { return [t locationInView:_view]; }

// screen points: the view's superview (the view is the picture, which may be zoomed); centroid and spread
- (CGPoint)screenCentroid:(CGFloat *)spread {
    NSMutableArray<NSValue *> *pts = [NSMutableArray array];
    for (UITouch *t in _touches) {
        if (t.phase == UITouchPhaseEnded || t.phase == UITouchPhaseCancelled) continue;
        [pts addObject:[NSValue valueWithCGPoint:[t locationInView:_view.superview]]];
    }
    if (pts.count < 2) { if (spread) *spread = 0; return pts.count ? pts[0].CGPointValue : CGPointZero; }
    CGPoint a = pts[0].CGPointValue, b = pts[1].CGPointValue;
    if (spread) *spread = hypot(a.x - b.x, a.y - b.y);
    return CGPointMake((a.x + b.x) / 2, (a.y + b.y) / 2);
}

- (void)endPinch {
    CGFloat s;
    CGPoint c = [self screenCentroid:&s];
    if (self.onPinch) self.onPinch(3, c, s);
}

- (CGPoint)centroid {
    CGPoint c = CGPointZero;
    NSUInteger n = 0;
    for (UITouch *t in _touches) {
        if (t.phase == UITouchPhaseEnded || t.phase == UITouchPhaseCancelled) continue;
        CGPoint p = [self loc:t];
        c.x += p.x; c.y += p.y; n++;
    }
    if (!n) return _lastC;
    return CGPointMake(c.x / n, c.y / n);
}

static CGFloat dist(CGPoint a, CGPoint b) { return hypot(a.x - b.x, a.y - b.y); }

- (NSUInteger)activeCount {
    NSUInteger n = 0;
    for (UITouch *t in _touches) if (t.phase != UITouchPhaseEnded && t.phase != UITouchPhaseCancelled) n++;
    return n;
}

// Two fingers: one lifted or landed (the screen briefly loses a finger close to the other, mostly one above
// the other, and finds it again): the centroid jumps by half their distance, which is no scroll. Move the
// reference points by the jump instead, so the scroll, the tap test and the pinch test go on from here.
- (void)rebaseTwo {
    CGPoint c = [self centroid];
    CGPoint s = [self screenCentroid:NULL];
    CGPoint oldS = _lastS;
    _twoStartC.x += c.x - _lastC.x; _twoStartC.y += c.y - _lastC.y;
    _twoStartS.x += s.x - oldS.x;   _twoStartS.y += s.y - oldS.y;
    _lastC = c;
    _lastS = s;
    _lastN = [self activeCount];
    if (_lastN == 2) [self screenCentroid:&_twoSpreadS]; // a finger back somewhere else is no pinch
}

#pragma mark - touches

- (void)touchesBegan:(NSSet<UITouch *> *)touches {
    [self stopInertia];
    [_touches unionSet:touches];
    if (_state == TMIdle) {
        if (_touches.count == 1) {
            _state = TMPending;
            [_tapTimer invalidate]; _tapTimer = nil; // soon after a tap: its press waits for this finger
            _primary = touches.anyObject;
            _start = _last = [self loc:_primary];
            ipd_pointer_speed_reset(&_glide); // every move starts exact
            // the cursor jumps under the finger right away — the press is sent once the gesture is clear
            // (as a trackpad it stays where it is)
            if (!_trackpad) [self pointer:IPDPointerMove button:IPDMouseLeft at:_start];
            _lastMoveT = 0;
            _longTimer = [NSTimer scheduledTimerWithTimeInterval:kLongPress target:self
                                                        selector:@selector(longPress) userInfo:nil repeats:NO];
        } else {
            [self enterTwo];
        }
    } else if (_state == TMPending) {
        [self enterTwo];
    } else if (_state == TMTwo && _touches.count > 2) {
        // fingers never land together: a third one soon after the second makes it a three-finger
        // gesture even if the two have started to scroll a little
        BOOL soon = CACurrentMediaTime() - _twoStart < 0.3;
        [self endScroll];
        if (_touches.count == 3 && (!_twoMoved || soon)) [self enterThree];
        else _state = TMDone; // more fingers, or the two were already scrolling
    } else if (_state == TMThree && _touches.count > 3) {
        _state = TMDone; // four or more fingers — not our gesture
    } else if (_state == TMTwo) {
        [self rebaseTwo]; // the second finger is back
    } else if (_state == TMPinch) {
        [self endPinch]; // a third finger: the pinch is over
        _state = TMDone;
    }
}

- (void)enterTwo {
    [self releaseTap];
    [_longTimer invalidate]; _longTimer = nil;
    if (_touches.count == 3) { [self enterThree]; return; }
    if (_touches.count != 2) { _state = TMDone; return; }
    _state = TMTwo;
    _twoStart = CACurrentMediaTime();
    _twoStartC = _lastC = [self centroid];
    NSArray<UITouch *> *two = _touches.allObjects;
    _twoSpread = dist([self loc:two[0]], [self loc:two[1]]);
    _twoStartS = _lastS = [self screenCentroid:&_twoSpreadS];
    _lastN = [self activeCount];
    _twoMoved = NO;
    _vel = CGPointZero;
    _lastMoveT = _twoStart;
    // the wheel scrolls whatever is under the cursor — put the cursor between the fingers (a trackpad
    // scrolls where the cursor is)
    if (!_trackpad) [self pointer:IPDPointerMove button:IPDMouseLeft at:_twoStartC];
}

- (void)enterThree {
    [_longTimer invalidate];
    _state = TMThree;
    _threeStart = CACurrentMediaTime();
    _threeStartC = [self centroid];
    _threeMoved = NO;
    _longTimer = [NSTimer scheduledTimerWithTimeInterval:kThreeHold target:self selector:@selector(threeHold) userInfo:nil repeats:NO];
}

- (void)threeHold {
    _longTimer = nil;
    if (_state != TMThree) return;
    _state = TMDone;
    CGPoint m = CGPointZero;
    NSUInteger n = 0;
    for (UITouch *t in _touches) {
        if (t.phase == UITouchPhaseEnded || t.phase == UITouchPhaseCancelled) continue;
        CGPoint p = [t locationInView:_view.superview];
        m.x += p.x; m.y += p.y; n++;
    }
    if (n) { m.x /= n; m.y /= n; }
    if (self.onThreeFingerHold) self.onThreeFingerHold(m);
}

// Holding a finger still holds the left button down (apps that act while the button is held);
// moving afterwards drags, lifting releases. Right click is the two-finger tap.
- (void)longPress {
    _longTimer = nil;
    if (_state != TMPending) return;
    BOOL down = ipd_tap_drag(&_tap); // tapped just before: the button is down already
    if (_trackpad && !down) [_client sendPointerRel:IPDPointerDown button:IPDMouseLeft dx:0 dy:0];
    else if (!_trackpad) [self pointer:IPDPointerDown button:IPDMouseLeft at:_start];
    _last = _start;
    _state = TMDrag;
}

- (void)touchesMoved:(NSSet<UITouch *> *)touches {
    switch (_state) {
    case TMPending: {
        if (![touches containsObject:_primary]) break;
        CGPoint p = [self loc:_primary];
        if (dist(p, _start) <= kSlop) break;
        [_longTimer invalidate]; _longTimer = nil;
        if (_trackpad) { // the cursor glides, the slop's way included; right after a tap it drags
            _state = ipd_tap_drag(&_tap) ? TMDrag : TMGlide;
            [self glideBy:CGPointMake(p.x - _start.x, p.y - _start.y)];
            _last = p;
            break;
        }
        _state = TMDrag;
        [self pointer:IPDPointerDown button:IPDMouseLeft at:_start];
        [self pointer:IPDPointerMove button:IPDMouseLeft at:p];
        _last = p;
        break;
    }
    case TMGlide:
    case TMDrag:
        if ([touches containsObject:_primary]) {
            CGPoint p = [self loc:_primary];
            if (_trackpad) [self glideBy:CGPointMake(p.x - _last.x, p.y - _last.y)]; // a drag after a long press too
            else [self pointer:IPDPointerMove button:IPDMouseLeft at:p];
            _last = p;
        }
        break;
    case TMTwo: {
        if ([self activeCount] != _lastN) { [self rebaseTwo]; break; } // a finger lifted within this step
        CGPoint c = [self centroid];
        if (!_twoMoved && self.onPinch && _lastN == 2) { // a pinch needs both fingers: one has no spread
            CGFloat s;
            CGPoint sc = [self screenCentroid:&s];
            if (fabs(s - _twoSpreadS) > kPinchSpread && dist(sc, _twoStartS) <= kSlop) {
                // the fingers spread or closed before moving together: a pinch, from where they landed
                _state = TMPinch;
                self.onPinch(1, _twoStartS, _twoSpreadS);
                self.onPinch(2, sc, s);
                break;
            }
            if (dist(sc, _twoStartS) > kSlop) _twoMoved = YES;
        } else if (!_twoMoved && dist(c, _twoStartC) > kSlop) _twoMoved = YES;
        if (!_twoMoved) break;
        CGPoint d = CGPointMake(c.x - _lastC.x, c.y - _lastC.y);
        _lastC = c;
        _lastS = [self screenCentroid:NULL];
        NSTimeInterval now = CACurrentMediaTime(), dt = now - _lastMoveT;
        _lastMoveT = now;
        if (dt > 0.001) {
            _vel.x = 0.6 * d.x / dt + 0.4 * _vel.x;
            _vel.y = 0.6 * d.y / dt + 0.4 * _vel.y;
        }
        CGFloat g = ipd_scroll_gain(hypot(_vel.x, _vel.y)); // fast moves go further, slow ones stay exact
        [self scrollBy:CGPointMake(d.x * g, d.y * g) phase:_scrolling ? 2 : 1];
        _scrolling = YES;
        break;
    }
    case TMPinch: {
        CGFloat s;
        CGPoint sc = [self screenCentroid:&s];
        // only with both fingers down: as they lift, one is often already up while the other still moves —
        // a lone finger has no spread, and taking it would throw the zoom and the pan back to the start
        if (s > 0 && self.onPinch) self.onPinch(2, sc, s);
        break;
    }
    case TMThree:
        {
            CGPoint c = [self centroid];
            CGFloat dx = c.x - _threeStartC.x, dy = c.y - _threeStartC.y;
            if (hypot(dx, dy) > kSwipeDistance) { // a swipe: fire once, ignore the rest of the gesture
                [_longTimer invalidate]; _longTimer = nil;
                _state = TMDone;
                int sx = 0, sy = 0;
                if (fabs(dx) > fabs(dy)) sx = dx > 0 ? 1 : -1; else sy = dy > 0 ? 1 : -1;
                if (self.onThreeFingerSwipe) self.onThreeFingerSwipe(sx, sy);
            } else if (hypot(dx, dy) > kSlop * 2) {
                [_longTimer invalidate]; _longTimer = nil; // moving: not a hold
                _threeMoved = YES;
            }
        }
        break;
    default:
        break;
    }
}

- (void)touchesEnded:(NSSet<UITouch *> *)touches { [self finish:touches cancelled:NO]; }
- (void)touchesCancelled:(NSSet<UITouch *> *)touches { [self finish:touches cancelled:YES]; }

- (void)finish:(NSSet<UITouch *> *)touches cancelled:(BOOL)cancelled {
    CGPoint before = _touches.count ? [self centroid] : CGPointZero;
    [_touches minusSet:touches];
    if (_state == TMThree && _touches.count) {
        // fingers lift one by one: the centroid of the rest jumps, which is no swipe — move the start along
        CGPoint after = [self centroid];
        _threeStartC.x += after.x - before.x;
        _threeStartC.y += after.y - before.y; // (a tap's fingers also come up one by one: still a tap)
    }
    switch (_state) {
    case TMPending:
        if (![touches containsObject:_primary]) break;
        [_longTimer invalidate]; _longTimer = nil;
        if (!cancelled) {
            if (_trackpad) [self tapped];
            else [self click:IPDMouseLeft at:_start];
            _lastTouch = _start; // a click is where text input usually goes
        } else [self releaseTap];
        _state = TMIdle;
        break;
    case TMDrag:
        if (![touches containsObject:_primary]) break;
        _last = [self loc:_primary];
        if (_trackpad) [_client sendPointerRel:IPDPointerUp button:IPDMouseLeft dx:0 dy:0];
        else [self pointer:IPDPointerUp button:IPDMouseLeft at:_last];
        _state = _touches.count ? TMDone : TMIdle;
        break;
    case TMGlide:
        if (![touches containsObject:_primary]) break;
        _state = _touches.count ? TMDone : TMIdle;
        break;
    case TMTwo:
        if (_touches.count) { [self rebaseTwo]; break; } // one finger lifted — avoid a jump
        if (!cancelled) {
            NSTimeInterval now = CACurrentMediaTime();
            if (!_twoMoved && now - _twoStart < kTwoTapMax && _twoSpread < kDoubleTapSpread) {
                // not two fingers but a fast double tap: the screen had not yet reported the first
                // finger lifting when the second tap began — two left clicks make a double click
                [self click:IPDMouseLeft at:_twoStartC];
                [self click:IPDMouseLeft at:_twoStartC];
                [_client log:[NSString stringWithFormat:@"two touches %.0f pt apart: taken as a double tap", _twoSpread]];
            } else if (!_twoMoved && now - _twoStart < kTwoTapMax) {
                [self click:IPDMouseRight at:_twoStartC];
            } else if (_twoMoved && now - _lastMoveT < 0.08 && hypot(_vel.x, _vel.y) > kInertiaMin) {
                [self endScroll];
                CGFloat g = ipd_scroll_gain(hypot(_vel.x, _vel.y)); // the flick carries on as fast as it went
                _vel.x *= g; _vel.y *= g;
                [self startInertia];
            }
        }
        [self endScroll];
        _state = TMIdle;
        break;
    case TMPinch:
        [self endPinch]; // one finger up ends it; the other one does nothing until it lifts
        _state = _touches.count ? TMDone : TMIdle;
        break;
    case TMThree:
        if (_touches.count) break; // wait until all three lift
        [_longTimer invalidate]; _longTimer = nil;
        if (!cancelled && !_threeMoved && CACurrentMediaTime() - _threeStart < kThreeTapMax && self.onThreeFingerTap) self.onThreeFingerTap();
        _state = TMIdle;
        break;
    case TMDone:
    case TMIdle:
        break;
    }
    if (!_touches.count && _state == TMDone) _state = TMIdle;
    if (!_touches.count) _primary = nil;
}

#pragma mark - scroll inertia

- (void)startInertia {
    _inertia = [CADisplayLink displayLinkWithTarget:self selector:@selector(inertiaTick:)];
    _inertiaT = CACurrentMediaTime();
    [_inertia addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
}

- (void)inertiaTick:(CADisplayLink *)link {
    CFTimeInterval now = CACurrentMediaTime(), dt = now - _inertiaT;
    _inertiaT = now;
    CGFloat k = exp(-4.0 * dt); // decay roughly like a trackpad
    _vel.x *= k; _vel.y *= k;
    if (hypot(_vel.x, _vel.y) < kInertiaStop) { [self stopInertia]; return; }
    [self scrollBy:CGPointMake(_vel.x * dt, _vel.y * dt) phase:_momentumSent ? 5 : 4];
    _momentumSent = YES;
}

- (void)stopInertia {
    if (_inertia && _momentumSent) [self scrollBy:CGPointZero phase:6]; // stopped, or a finger landed
    _momentumSent = NO;
    [_inertia invalidate];
    _inertia = nil;
}

@end
