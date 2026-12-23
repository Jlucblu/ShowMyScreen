#import "IPDFloatingPanel.h"
#import "IPDIcons.h"
#import "IPDPanel.h"
#import "IPDCompat.h"
#import "IPDHostPicker.h" // IPDMenuPage
#import "IPDMenuViews.h"  // IPDSpeedDial

static const CGFloat kIcon = 31; // pt, as in the sketch

static UIColor *rgb(int hex) {
    return [UIColor colorWithRed:(hex >> 16 & 255) / 255.0 green:(hex >> 8 & 255) / 255.0 blue:(hex & 255) / 255.0 alpha:1];
}

static const NSInteger kGlowTag = 7301;
static const NSTimeInterval kIdle = 6;   // s without a touch on the panel before it fades away by itself
static const NSTimeInterval kFade = 0.6; // that fade, slower than a closing tap's

static UIImage *icon(void (^draw)(CGContextRef c, CGFloat s)) {
    UIGraphicsBeginImageContextWithOptions(CGSizeMake(kIcon, kIcon), NO, 0);
    draw(UIGraphicsGetCurrentContext(), kIcon);
    UIImage *img = UIGraphicsGetImageFromCurrentImageContext();
    UIGraphicsEndImageContext();
    return img;
}

// UIButton on iOS 10 may put its image view under subviews added later: the circles must stay below the icon.
@interface IPDPanelButton : UIButton
@end
@implementation IPDPanelButton
- (void)layoutSubviews {
    [super layoutSubviews];
    if (self.imageView) [self bringSubviewToFront:self.imageView];
}
@end

@implementation IPDFloatingPanel {
    NSArray<UIButton *> *_all, *_buttons; // every button; those shown now
    UIButton *_speed, *_rate, *_stats, *_pad, *_kb, *_lock;
    IPDSpeedDial *_dial; // the icon of _speed
    UIImage *_statsOn, *_statsOff, *_padOn, *_padOff, *_lockOn, *_lockOff;
    int _side;
    NSTimer *_idle;
}

- (instancetype)initWithFrame:(CGRect)frame {
    if ((self = [super initWithFrame:frame])) {
        self.backgroundColor = [UIColor colorWithRed:0x22 / 255.0 green:0x2a / 255.0 blue:0x37 / 255.0 alpha:1];
        // a light shadow; the path is set with the frame, so it costs next to nothing over the video
        self.layer.shadowColor = [UIColor colorWithRed:0.03 green:0.07 blue:0.11 alpha:1].CGColor;
        self.layer.shadowOpacity = 0.19;
        self.layer.shadowOffset = CGSizeMake(0, 2);
        self.layer.shadowRadius = 3;
        self.hidden = YES;
        self.alpha = 0;
        UIColor *white = UIColor.whiteColor;
        UIButton *menu = [self button:icon(^(CGContextRef c, CGFloat s) { ipd_icon_gear(c, s, white.CGColor); }) action:@selector(menuTapped)];
        UIButton *kb = _kb = [self button:icon(^(CGContextRef c, CGFloat s) { ipd_icon_keyboard(c, s, white.CGColor); }) action:@selector(keyboardTapped)];
        UIColor *lit = rgb(0x62b8ff);
        _padOn = icon(^(CGContextRef c, CGFloat s) { ipd_icon_trackpad(c, s, lit.CGColor); });
        _padOff = icon(^(CGContextRef c, CGFloat s) { ipd_icon_trackpad(c, s, white.CGColor); });
        _pad = [self button:_padOff action:@selector(trackpadTapped)];
        UIButton *speed = _speed = [self button:nil action:@selector(speedTapped)];
        _dial = [[IPDSpeedDial alloc] initWithSize:kIcon show:^(UIImage *img) { [speed setImage:img forState:UIControlStateNormal]; }];
        [_dial turnTo:0 animated:NO];
        _rate = [self button:nil action:@selector(rateTapped)];
        _rate.hidden = YES; // until the host says it has the setting
        // two clear states, as in sketch 004: on — a blue icon on a lit circle, off — a plain white icon
        UIColor *blue = rgb(0x62b8ff);
        _statsOn = icon(^(CGContextRef c, CGFloat s) { ipd_icon_stats_on(c, s, blue.CGColor); });
        _statsOff = icon(^(CGContextRef c, CGFloat s) { ipd_icon_stats(c, s, white.CGColor); });
        _stats = [self button:_statsOff action:@selector(statsTapped)];
        UIColor *amber = rgb(0xe6930f); // the light amber darkened with a turn towards orange: dark yellow on the edge of orange
        _lockOn = icon(^(CGContextRef c, CGFloat s) { ipd_icon_lock(c, s, amber.CGColor, true); });
        _lockOff = icon(^(CGContextRef c, CGFloat s) { ipd_icon_lock(c, s, white.CGColor, false); });
        _lock = [self button:_lockOff action:@selector(lockTapped)];
        UIColor *red = [UIColor colorWithRed:1 green:0x50 / 255.0 blue:0x48 / 255.0 alpha:1];
        UIButton *off = [self button:icon(^(CGContextRef c, CGFloat s) { ipd_icon_power(c, s, red.CGColor); }) action:@selector(disconnectTapped)];
        _all = @[menu, kb, _pad, _speed, _rate, _stats, _lock, off];
        [self hold:menu page:IPDMenuComputers];
        [self hold:_pad page:IPDMenuControls];
        [self hold:_speed page:IPDMenuQuality];
        [self hold:_stats page:IPDMenuDiagnostics];
        _buttons = [self present];
    }
    return self;
}

- (NSArray<UIButton *> *)present {
    return [_all filteredArrayUsingPredicate:[NSPredicate predicateWithBlock:^BOOL(UIButton *b, NSDictionary *_) { return !b.hidden; }]];
}

- (void)setRate:(int)mbit steps:(NSArray<NSNumber *> *)steps autoBars:(int)autoBars {
    BOOL had = !_rate.hidden;
    _rate.hidden = mbit <= 0;
    if (mbit > 0) [_rate setImage:icon(^(CGContextRef c, CGFloat s) {
        int v[3], n = 0;
        for (NSNumber *x in steps) if (n < 3) v[n++] = x.intValue;
        ipd_icon_rate(c, s, UIColor.whiteColor.CGColor, mbit, v, n, autoBars);
    }) forState:UIControlStateNormal];
    if (had == !_rate.hidden) return;
    _buttons = [self present];
    if (self.shown) [self showAtSide:_side]; // the panel is open: laid out anew with or without the button
}

- (UIButton *)button:(UIImage *)img action:(SEL)sel {
    UIButton *b = [IPDPanelButton buttonWithType:UIButtonTypeCustom];
    [b setImage:img forState:UIControlStateNormal];
    b.adjustsImageWhenHighlighted = NO;
    b.layer.cornerRadius = IPD_PANEL_BUTTON / 2.0;
    CGRect circle = CGRectMake(0, 0, IPD_PANEL_BUTTON, IPD_PANEL_BUTTON);
    // the press glow under the icon (a button's state shows in its icon's colour only)
    UIView *glow = [[UIView alloc] initWithFrame:circle];
    glow.tag = kGlowTag;
    glow.backgroundColor = rgb(0x46566c);
    glow.layer.cornerRadius = IPD_PANEL_BUTTON / 2.0;
    glow.userInteractionEnabled = NO;
    glow.alpha = 0;
    [b insertSubview:glow atIndex:0];
    [b addTarget:self action:@selector(pressIn:) forControlEvents:UIControlEventTouchDown | UIControlEventTouchDragEnter];
    [b addTarget:self action:@selector(pressOut:) forControlEvents:UIControlEventTouchUpInside | UIControlEventTouchUpOutside |
                                                               UIControlEventTouchDragExit | UIControlEventTouchCancel];
    [b addTarget:self action:sel forControlEvents:UIControlEventTouchUpInside];
    [self addSubview:b];
    return b;
}

- (void)hold:(UIButton *)b page:(IPDMenuPage)page {
    UILongPressGestureRecognizer *g = [[UILongPressGestureRecognizer alloc] initWithTarget:self action:@selector(held:)];
    g.minimumPressDuration = 0.65;
    b.tag = page;
    [b addGestureRecognizer:g]; // it cancels the button's own tap
}

- (void)held:(UILongPressGestureRecognizer *)g {
    if (g.state == UIGestureRecognizerStateBegan && self.onHold) self.onHold(g.view.tag);
}

// A light press highlight: the circle grows in from 80 % and fades out after release.
- (void)pressIn:(UIButton *)b {
    [_idle invalidate]; // a finger on a button: no fading under it
    UIView *glow = [b viewWithTag:kGlowTag];
    [glow.layer removeAllAnimations];
    glow.alpha = 0;
    glow.transform = CGAffineTransformMakeScale(0.8, 0.8);
    [UIView animateWithDuration:0.1 delay:0 options:UIViewAnimationOptionAllowUserInteraction animations:^{
        glow.alpha = 1;
        glow.transform = CGAffineTransformIdentity;
    } completion:nil];
}

// The panel fades away by itself after kIdle without a touch on it; each press starts the wait over.
- (void)armIdle {
    [_idle invalidate];
    __weak IPDFloatingPanel *weakSelf = self;
    _idle = ipdTimer(kIdle, NO, ^{ [weakSelf fadeAway]; });
}

- (void)fadeAway {
    if (self.hidden) return;
    [UIView animateWithDuration:kFade delay:0 options:UIViewAnimationOptionCurveEaseInOut | UIViewAnimationOptionAllowUserInteraction
                     animations:^{ self.alpha = 0; }
                     completion:^(BOOL done) { if (done && self.alpha == 0) self.hidden = YES; }];
}

- (void)pressOut:(UIButton *)b {
    [self armIdle];
    UIView *glow = [b viewWithTag:kGlowTag];
    // a quick tap still shows the circle for a moment before it fades
    [UIView animateWithDuration:0.25 delay:0.06
                        options:UIViewAnimationOptionBeginFromCurrentState | UIViewAnimationOptionAllowUserInteraction
                     animations:^{ glow.alpha = 0; } completion:nil];
}

// the scale reads as speed: full sharpness on the left, balance on top, low latency on the right (the
// longest trail, "full throttle")
static int needle(IPDStreamMode m) { return m == IPDStreamLowLatency ? 2 : m == IPDStreamBalanced ? 1 : 0; }

- (void)setStreamMode:(IPDStreamMode)mode {
    _streamMode = mode;
    [_dial turnTo:needle(mode) animated:self.shown];
}

- (void)setStatsShown:(BOOL)shown {
    _statsShown = shown;
    [_stats setImage:shown ? _statsOn : _statsOff forState:UIControlStateNormal];
}

- (void)setTrackpad:(BOOL)on {
    _trackpad = on;
    [_pad setImage:on ? _padOn : _padOff forState:UIControlStateNormal];
}

- (void)setLocked:(BOOL)locked {
    _locked = locked;
    [_lock setImage:locked ? _lockOn : _lockOff forState:UIControlStateNormal];
    for (UIButton *b in @[_kb, _pad]) {
        b.enabled = !locked; // view only: nothing to type or point with
        if (self.shown) b.alpha = [self restAlpha:b];
    }
}

- (CGFloat)restAlpha:(UIButton *)b { return b.enabled ? 1 : 0.28; }

- (BOOL)shown { return !self.hidden && self.alpha > 0; }

- (void)showAtSide:(int)side {
    _side = side;
    CGSize b = self.superview.bounds.size;
    IPDPanelFrame f = ipd_panel_frame(side, (int)_buttons.count, b.width, b.height);
    self.transform = CGAffineTransformIdentity;
    self.frame = CGRectMake(f.x, f.y, f.w, f.h);
    self.layer.cornerRadius = IPD_PANEL_THICK / 2.0;
    self.layer.shadowPath = [UIBezierPath bezierPathWithRoundedRect:self.bounds cornerRadius:IPD_PANEL_THICK / 2.0].CGPath;
    BOOL across = side == IPD_SIDE_LEFT || side == IPD_SIDE_RIGHT;
    CGFloat inset = (IPD_PANEL_THICK - IPD_PANEL_BUTTON) / 2.0;
    [_buttons enumerateObjectsUsingBlock:^(UIButton *btn, NSUInteger i, BOOL *stop) {
        CGFloat along = 8 + i * IPD_PANEL_BUTTON;
        btn.frame = across ? CGRectMake(inset, along, IPD_PANEL_BUTTON, IPD_PANEL_BUTTON)
                           : CGRectMake(along, inset, IPD_PANEL_BUTTON, IPD_PANEL_BUTTON);
        btn.alpha = 0;
    }];
    [self.superview bringSubviewToFront:self];
    self.hidden = NO;
    self.alpha = 0;
    self.transform = CGAffineTransformMakeScale(0.93, 0.93);
    [UIView animateWithDuration:0.16 animations:^{
        self.alpha = 1;
        self.transform = CGAffineTransformIdentity;
    }];
    [self armIdle];
    // the icons a moment later, as in the sketch
    [UIView animateWithDuration:0.12 delay:0.1 options:0 animations:^{
        for (UIButton *btn in self->_buttons) btn.alpha = [self restAlpha:btn];
    } completion:nil];
}

- (void)hide {
    [_idle invalidate];
    if (self.hidden) return;
    [UIView animateWithDuration:0.16 animations:^{
        self.alpha = 0;
        self.transform = CGAffineTransformMakeScale(0.93, 0.93);
    } completion:^(BOOL done) {
        if (self.alpha == 0) { self.hidden = YES; self.transform = CGAffineTransformIdentity; }
    }];
}

- (void)menuTapped { if (self.onMenu) self.onMenu(); }
- (void)keyboardTapped { if (self.onKeyboard) self.onKeyboard(); }
- (void)speedTapped { if (self.onStreamMode) self.onStreamMode(); }
- (void)rateTapped { if (self.onRate) self.onRate(); }
- (void)statsTapped { if (self.onStats) self.onStats(); }
- (void)trackpadTapped { if (self.onTrackpad) self.onTrackpad(); }
- (void)lockTapped { if (self.onLock) self.onLock(); }
- (void)disconnectTapped { if (self.onDisconnect) self.onDisconnect(); }

@end
