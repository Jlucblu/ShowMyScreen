#import "IPDFloatingPanel.h"
#import "IPDIcons.h"
#import "IPDPanel.h"

static const CGFloat kIcon = 31; // pt, as in the sketch

static UIColor *rgb(int hex) {
    return [UIColor colorWithRed:(hex >> 16 & 255) / 255.0 green:(hex >> 8 & 255) / 255.0 blue:(hex & 255) / 255.0 alpha:1];
}

static const NSInteger kGlowTag = 7301, kOnTag = 7302;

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
    NSArray<UIButton *> *_buttons;
    UIButton *_speed, *_stats;
    UIImage *_speedImages[3];
    UIImage *_statsOn, *_statsOff;
    int _side;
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
        UIButton *kb = [self button:icon(^(CGContextRef c, CGFloat s) { ipd_icon_keyboard(c, s, white.CGColor); }) action:@selector(keyboardTapped)];
        for (int p = 0; p < 3; p++) _speedImages[p] = icon(^(CGContextRef c, CGFloat s) { ipd_icon_speed(c, s, white.CGColor, p); });
        _speed = [self button:_speedImages[2] action:@selector(speedTapped)];
        // two clear states, as in sketch 004: on — a blue icon on a lit circle, off — a plain white icon
        UIColor *blue = rgb(0x62b8ff);
        _statsOn = icon(^(CGContextRef c, CGFloat s) { ipd_icon_stats(c, s, blue.CGColor); });
        _statsOff = icon(^(CGContextRef c, CGFloat s) { ipd_icon_stats(c, s, white.CGColor); });
        _stats = [self button:_statsOff action:@selector(statsTapped)];
        UIColor *red = [UIColor colorWithRed:1 green:0x50 / 255.0 blue:0x48 / 255.0 alpha:1];
        UIButton *off = [self button:icon(^(CGContextRef c, CGFloat s) { ipd_icon_power(c, s, red.CGColor); }) action:@selector(disconnectTapped)];
        _buttons = @[menu, kb, _speed, _stats, off];
    }
    return self;
}

- (UIButton *)button:(UIImage *)img action:(SEL)sel {
    UIButton *b = [IPDPanelButton buttonWithType:UIButtonTypeCustom];
    [b setImage:img forState:UIControlStateNormal];
    b.adjustsImageWhenHighlighted = NO;
    b.layer.cornerRadius = IPD_PANEL_BUTTON / 2.0;
    CGRect circle = CGRectMake(0, 0, IPD_PANEL_BUTTON, IPD_PANEL_BUTTON);
    // the "on" circle (stats) and, above it, the press glow; both sit under the icon
    UIView *on = [[UIView alloc] initWithFrame:circle];
    on.tag = kOnTag;
    on.backgroundColor = rgb(0x34465b);
    on.layer.cornerRadius = IPD_PANEL_BUTTON / 2.0;
    on.userInteractionEnabled = NO;
    on.hidden = YES;
    [b insertSubview:on atIndex:0];
    UIView *glow = [[UIView alloc] initWithFrame:circle];
    glow.tag = kGlowTag;
    glow.backgroundColor = rgb(0x46566c);
    glow.layer.cornerRadius = IPD_PANEL_BUTTON / 2.0;
    glow.userInteractionEnabled = NO;
    glow.alpha = 0;
    [b insertSubview:glow aboveSubview:on];
    [b addTarget:self action:@selector(pressIn:) forControlEvents:UIControlEventTouchDown | UIControlEventTouchDragEnter];
    [b addTarget:self action:@selector(pressOut:) forControlEvents:UIControlEventTouchUpInside | UIControlEventTouchUpOutside |
                                                               UIControlEventTouchDragExit | UIControlEventTouchCancel];
    [b addTarget:self action:sel forControlEvents:UIControlEventTouchUpInside];
    [self addSubview:b];
    return b;
}

// A light press highlight: the circle grows in from 80 % and fades out after release.
- (void)pressIn:(UIButton *)b {
    UIView *glow = [b viewWithTag:kGlowTag];
    [glow.layer removeAllAnimations];
    glow.alpha = 0;
    glow.transform = CGAffineTransformMakeScale(0.8, 0.8);
    [UIView animateWithDuration:0.1 delay:0 options:UIViewAnimationOptionAllowUserInteraction animations:^{
        glow.alpha = 1;
        glow.transform = CGAffineTransformIdentity;
    } completion:nil];
}

- (void)pressOut:(UIButton *)b {
    UIView *glow = [b viewWithTag:kGlowTag];
    // a quick tap still shows the circle for a moment before it fades
    [UIView animateWithDuration:0.25 delay:0.06
                        options:UIViewAnimationOptionBeginFromCurrentState | UIViewAnimationOptionAllowUserInteraction
                     animations:^{ glow.alpha = 0; } completion:nil];
}

static int needle(IPDStreamMode m) { return m == IPDStreamLowLatency ? 0 : m == IPDStreamBalanced ? 1 : 2; }

- (void)setStreamMode:(IPDStreamMode)mode {
    _streamMode = mode;
    [_speed setImage:_speedImages[needle(mode)] forState:UIControlStateNormal];
}

- (void)setStatsShown:(BOOL)shown {
    _statsShown = shown;
    [_stats setImage:shown ? _statsOn : _statsOff forState:UIControlStateNormal];
    [_stats viewWithTag:kOnTag].hidden = !shown;
}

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
    // the icons a moment later, as in the sketch
    [UIView animateWithDuration:0.12 delay:0.1 options:0 animations:^{
        for (UIButton *btn in self->_buttons) btn.alpha = 1;
    } completion:nil];
}

- (void)hide {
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
- (void)statsTapped { if (self.onStats) self.onStats(); }
- (void)disconnectTapped { if (self.onDisconnect) self.onDisconnect(); }

@end
