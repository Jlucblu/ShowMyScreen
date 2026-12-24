#import "IPDMenuViews.h"
#import "IPDAddress.h"
#import "IPDIcons.h"
#import <QuartzCore/QuartzCore.h>

UIColor *ipdRGB(uint32_t hex) {
    return [UIColor colorWithRed:(hex >> 16 & 255) / 255.0 green:(hex >> 8 & 255) / 255.0 blue:(hex & 255) / 255.0 alpha:1];
}

UIImage *ipdIcon(CGFloat s, void (^draw)(CGContextRef c)) {
    UIGraphicsBeginImageContextWithOptions(CGSizeMake(s, s), NO, 0);
    draw(UIGraphicsGetCurrentContext());
    UIImage *img = UIGraphicsGetImageFromCurrentImageContext();
    UIGraphicsEndImageContext();
    return img;
}

static UILabel *label(UIView *in, CGFloat size, UIFontWeight weight, UIColor *color) {
    UILabel *l = [UILabel new];
    l.font = [UIFont systemFontOfSize:size weight:weight];
    l.textColor = color;
    [in addSubview:l];
    return l;
}

// The light under a finger: at once, then fading out (a quick tap still shows it for a moment), as on the panel.
void ipdPress(UIView *v, BOOL on, UIColor *lit, UIColor *rest) {
    if (on) { [v.layer removeAllAnimations]; v.backgroundColor = lit; return; }
    [UIView animateWithDuration:0.25 delay:0.06 options:UIViewAnimationOptionBeginFromCurrentState | UIViewAnimationOptionAllowUserInteraction
                     animations:^{ v.backgroundColor = rest; } completion:nil];
}

@implementation IPDMenuBody
- (instancetype)initWithFrame:(CGRect)f {
    if ((self = [super initWithFrame:f])) self.delaysContentTouches = NO;
    return self;
}
- (BOOL)touchesShouldCancelInContentView:(UIView *)v {
    return [v isKindOfClass:IPDMenuRow.class] || [v isKindOfClass:IPDMenuCard.class] || [super touchesShouldCancelInContentView:v];
}
@end

@implementation IPDMenuFade
+ (Class)layerClass { return CAGradientLayer.class; }
- (instancetype)initWithFrame:(CGRect)f {
    if ((self = [super initWithFrame:f])) {
        self.userInteractionEnabled = NO;
        UIColor *c = ipdRGB(0x222a37);
        ((CAGradientLayer *)self.layer).colors = @[(id)[c colorWithAlphaComponent:0].CGColor, (id)c.CGColor];
    }
    return self;
}
@end

@implementation IPDSpeedDial {
    CGFloat _size;
    void (^_show)(UIImage *);
    NSMutableDictionary<NSNumber *, UIImage *> *_images; // by position, in 1/16
    CADisplayLink *_link;
    double _at, _from, _start;
    int _to;
}
- (instancetype)initWithSize:(CGFloat)size show:(void (^)(UIImage *))show {
    if ((self = [super init])) {
        _size = size;
        _show = [show copy];
        _images = [NSMutableDictionary dictionary];
    }
    return self;
}
- (void)draw {
    NSNumber *k = @(lround(_at * 16));
    UIImage *img = _images[k];
    if (!img) {
        const CGFloat s = _size;
        img = _images[k] = ipdIcon(s, ^(CGContextRef c) { ipd_icon_speed(c, s, UIColor.whiteColor.CGColor, k.intValue / 16.0); });
    }
    _show(img);
}
- (void)turnTo:(int)position animated:(BOOL)animated {
    if (animated && _to == position) return; // there, or on its way
    [_link invalidate];
    _link = nil;
    _to = position;
    if (!animated) { _at = position; [self draw]; return; }
    _from = _at;
    _start = CACurrentMediaTime();
    _link = [CADisplayLink displayLinkWithTarget:self selector:@selector(step)]; // holds self until it ends
    [_link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
}
- (void)step {
    const double t = MIN(1, (CACurrentMediaTime() - _start) / 0.2);
    _at = _from + (_to - _from) * t * (2 - t); // slows down at the end
    if (t >= 1) { [_link invalidate]; _link = nil; }
    [self draw];
}
@end

@implementation IPDMenuRow {
    UIImageView *_iconView;
    UILabel *_chevron;
    UIView *_hair;
}

- (instancetype)initWithFrame:(CGRect)f {
    if ((self = [super initWithFrame:f])) {
        _inset = 21;
        _title = label(self, 19, UIFontWeightRegular, UIColor.whiteColor);
        _sub = label(self, 15, UIFontWeightRegular, ipdRGB(0xbcbcbc));
        _value = label(self, 19, UIFontWeightRegular, ipdRGB(IPD_BLUE));
        _value.textAlignment = NSTextAlignmentRight;
        _value.lineBreakMode = NSLineBreakByTruncatingMiddle;
        _iconView = [UIImageView new];
        [self addSubview:_iconView];
        _chevron = label(self, 26, UIFontWeightLight, ipdRGB(0xb6b6bc));
        _chevron.text = @"›";
        _chevron.hidden = YES;
        _hair = [UIView new];
        _hair.backgroundColor = [UIColor colorWithWhite:1 alpha:0.12];
        _hair.hidden = YES;
        [self addSubview:_hair];
        [self addTarget:self action:@selector(tapped) forControlEvents:UIControlEventTouchUpInside];
        self.isAccessibilityElement = NO;
    }
    return self;
}

- (void)tapped { if (self.action) self.action(); }
- (void)setIcon:(UIImage *)icon { _icon = icon; _iconView.image = icon; [self setNeedsLayout]; }
- (void)setMore:(BOOL)more { _more = more; _chevron.hidden = !more; [self setNeedsLayout]; }
- (void)setLine:(BOOL)line { _line = line; _hair.hidden = !line; }

- (void)setControl:(UIView *)control {
    [_control removeFromSuperview];
    _control = control;
    if (control) [self addSubview:control];
}

- (void)setAction:(void (^)(void))action {
    _action = [action copy];
    // for VoiceOver a row with an action is one button
    self.isAccessibilityElement = action != nil;
    self.accessibilityTraits = action ? UIAccessibilityTraitButton : UIAccessibilityTraitNone;
}
- (NSString *)accessibilityLabel { return _title.text; }
- (NSString *)accessibilityValue { return _value.text; }

- (void)setHighlighted:(BOOL)on {
    const BOOL was = self.highlighted;
    [super setHighlighted:on];
    if (was != on && self.action) ipdPress(self, on, [UIColor colorWithWhite:1 alpha:0.12], UIColor.clearColor);
}

- (void)layoutSubviews {
    [super layoutSubviews];
    const CGFloat w = self.bounds.size.width, h = self.bounds.size.height;
    CGFloat x = _inset, r = w - _inset;
    _hair.frame = CGRectMake(0, 0, w, 1 / UIScreen.mainScreen.scale);
    if (_icon) {
        _iconView.frame = CGRectMake(x, (h - 26) / 2, 26, 26);
        x += 26 + 15;
    }
    if (_more) {
        CGSize c = [_chevron sizeThatFits:CGSizeMake(40, h)];
        _chevron.frame = CGRectMake(r - c.width, (h - c.height) / 2 - 2, c.width, c.height);
        r -= c.width + 12;
    }
    if (_control) {
        CGSize c = _control.bounds.size;
        _control.frame = CGRectMake(r - c.width, (h - c.height) / 2, c.width, c.height);
        r -= c.width + 12;
    }
    BOOL two = _sub.text.length > 0;
    CGFloat tw = MIN(ceil(MAX([_title sizeThatFits:CGSizeZero].width, two ? [_sub sizeThatFits:CGSizeZero].width : 0)), r - x);
    CGFloat vw = _value.text.length ? MIN(ceil([_value sizeThatFits:CGSizeZero].width), MAX((r - x) / 2, r - x - tw - 12)) : 0;
    if (vw) tw = MIN(tw, r - x - vw - 12);
    _title.frame = CGRectMake(x, two ? h / 2 - 23 : 0, tw, two ? 24 : h);
    _sub.frame = CGRectMake(x, h / 2 + 2, tw, 19);
    _value.frame = CGRectMake(r - vw, 0, vw, h);
}

@end

@implementation IPDMenuCard

- (instancetype)initWithFrame:(CGRect)f {
    if ((self = [super initWithFrame:f])) {
        _icon = [UIImageView new];
        [self addSubview:_icon];
        UIColor *soft = ipdRGB(0xc4cedb);
        _title = label(self, 15, UIFontWeightRegular, soft);
        _value = label(self, 18, UIFontWeightMedium, UIColor.whiteColor);
        _value.adjustsFontSizeToFitWidth = YES;
        _value.minimumScaleFactor = 0.8;
        _sub = label(self, 14, UIFontWeightRegular, soft);
        [self addTarget:self action:@selector(tapped) forControlEvents:UIControlEventTouchUpInside];
        self.isAccessibilityElement = YES;
        self.accessibilityTraits = UIAccessibilityTraitButton;
    }
    return self;
}

- (void)tapped { if (self.action) self.action(); }
- (NSString *)accessibilityLabel { return _title.text; }
- (NSString *)accessibilityValue { return _value.text; }

- (void)setHighlighted:(BOOL)on {
    const BOOL was = self.highlighted;
    [super setHighlighted:on];
    if (was != on) ipdPress(self, on, [ipdRGB(IPD_BLUE) colorWithAlphaComponent:0.26], UIColor.clearColor);
}

- (void)layoutSubviews {
    [super layoutSubviews];
    const CGFloat w = self.bounds.size.width, h = self.bounds.size.height, x = 24 + 44 + 12;
    _icon.frame = CGRectMake(24, (h - 44) / 2, 44, 44);
    BOOL sub = _sub.text.length > 0;
    CGFloat y = (h - (sub ? 66 : 44)) / 2;
    _title.frame = CGRectMake(x, y, w - x - 10, 18);
    _value.frame = CGRectMake(x, y + 21, w - x - 10, 23);
    _sub.frame = CGRectMake(x, y + 48, w - x - 10, 18);
}

@end

@implementation IPDMenuTabs {
    NSMutableArray<UIControl *> *_tabs;
    NSMutableArray<UIView *> *_lines;
    NSArray<void (^)(CGContextRef, CGFloat, CGColorRef)> *_icons;
}

enum { kTabIcon = 1, kTabTitle = 2 };

- (instancetype)initWithTitles:(NSArray<NSString *> *)titles icons:(NSArray<void (^)(CGContextRef, CGFloat, CGColorRef)> *)icons {
    if ((self = [super initWithFrame:CGRectZero])) {
        self.backgroundColor = ipdRGB(0x161e29);
        self.layer.cornerRadius = 32;
        self.clipsToBounds = YES;
        _icons = icons;
        _tabs = [NSMutableArray array];
        _lines = [NSMutableArray array];
        for (NSUInteger i = 0; i < titles.count; i++) {
            UIControl *t = [UIControl new];
            UIImageView *v = [UIImageView new];
            v.tag = kTabIcon;
            [t addSubview:v];
            UILabel *l = label(t, 13, UIFontWeightRegular, UIColor.whiteColor);
            l.tag = kTabTitle;
            l.text = titles[i];
            l.textAlignment = NSTextAlignmentCenter;
            t.isAccessibilityElement = YES;
            t.accessibilityLabel = titles[i];
            [t addTarget:self action:@selector(tapped:) forControlEvents:UIControlEventTouchUpInside];
            [t addTarget:self action:@selector(pressIn:) forControlEvents:UIControlEventTouchDown | UIControlEventTouchDragEnter];
            [t addTarget:self action:@selector(pressOut:) forControlEvents:UIControlEventTouchUpInside | UIControlEventTouchUpOutside |
                                                                           UIControlEventTouchDragExit | UIControlEventTouchCancel];
            [self addSubview:t];
            [_tabs addObject:t];
            if (i) {
                UIView *line = [UIView new];
                line.backgroundColor = [UIColor colorWithWhite:1 alpha:0.16];
                [self addSubview:line];
                [_lines addObject:line];
            }
        }
        self.selected = 0;
    }
    return self;
}

- (void)tapped:(UIControl *)t { if (self.onSelect) self.onSelect((NSInteger)[_tabs indexOfObject:t]); }

- (void)pressIn:(UIControl *)t { ipdPress(t, YES, ipdRGB(0x46566c), nil); }
- (void)pressOut:(UIControl *)t {
    BOOL on = (NSInteger)[_tabs indexOfObject:t] == _selected;
    t.backgroundColor = ipdRGB(0x46566c); // the tap itself has set the tab's own colour already
    ipdPress(t, NO, nil, on ? ipdRGB(0x354960) : [ipdRGB(0x354960) colorWithAlphaComponent:0]);
}

- (void)setSelected:(NSInteger)selected {
    _selected = selected;
    [_tabs enumerateObjectsUsingBlock:^(UIControl *t, NSUInteger i, BOOL *stop) {
        BOOL on = (NSInteger)i == selected;
        UIColor *color = ipdRGB(on ? 0x94d1ff : 0xbcc7d6);
        t.backgroundColor = on ? ipdRGB(0x354960) : UIColor.clearColor;
        t.accessibilityTraits = UIAccessibilityTraitButton | (on ? UIAccessibilityTraitSelected : 0);
        void (^draw)(CGContextRef, CGFloat, CGColorRef) = self->_icons[i];
        ((UIImageView *)[t viewWithTag:kTabIcon]).image = ipdIcon(23, ^(CGContextRef c) { draw(c, 23, color.CGColor); });
        UILabel *l = [t viewWithTag:kTabTitle];
        l.textColor = color;
        l.font = [UIFont systemFontOfSize:13 weight:on ? UIFontWeightSemibold : UIFontWeightRegular];
    }];
}

- (void)layoutSubviews {
    [super layoutSubviews];
    const CGFloat h = self.bounds.size.height, w = self.bounds.size.width / _tabs.count;
    [_tabs enumerateObjectsUsingBlock:^(UIControl *t, NSUInteger i, BOOL *stop) {
        t.frame = CGRectMake(i * w, 0, w, h);
        [t viewWithTag:kTabIcon].frame = CGRectMake((w - 23) / 2, 11, 23, 23);
        [t viewWithTag:kTabTitle].frame = CGRectMake(2, 36, w - 4, 17);
        if (i) self->_lines[i - 1].frame = CGRectMake(i * w, 16, 1, 32);
    }];
}

@end

@implementation IPDMenuSlider

- (instancetype)initWithFrame:(CGRect)f {
    if ((self = [super initWithFrame:f])) {
        self.contentMode = UIViewContentModeRedraw;
        self.opaque = NO;
        // the line is drawn below (the system's has no gap round the thumb)
        UIImage *none = ipdIcon(4, ^(CGContextRef c) {});
        [self setMinimumTrackImage:none forState:UIControlStateNormal];
        [self setMaximumTrackImage:none forState:UIControlStateNormal];
        UIGraphicsBeginImageContextWithOptions(CGSizeMake(32, 18), NO, 0);
        [UIColor.whiteColor setFill];
        [[UIBezierPath bezierPathWithRoundedRect:CGRectMake(0, 0, 32, 18) cornerRadius:9] fill];
        UIImage *thumb = UIGraphicsGetImageFromCurrentImageContext();
        UIGraphicsEndImageContext();
        [self setThumbImage:thumb forState:UIControlStateNormal];
        [self setThumbImage:thumb forState:UIControlStateHighlighted];
        [self addTarget:self action:@selector(setNeedsDisplay) forControlEvents:UIControlEventValueChanged];
    }
    return self;
}

- (CGRect)thumb { return CGRectMake((self.bounds.size.width - 32) * self.value, (self.bounds.size.height - 18) / 2, 32, 18); }
- (CGRect)thumbRectForBounds:(CGRect)b trackRect:(CGRect)t value:(float)v { return CGRectMake((b.size.width - 32) * v, (b.size.height - 18) / 2, 32, 18); }
- (void)setValue:(float)value animated:(BOOL)animated { [super setValue:value animated:animated]; [self setNeedsDisplay]; }
- (void)setValue:(float)value { [super setValue:value]; [self setNeedsDisplay]; }

// a finger anywhere near the thumb takes it: 44 pt, as in the sketch
- (BOOL)beginTrackingWithTouch:(UITouch *)touch withEvent:(UIEvent *)event {
    return CGRectContainsPoint(CGRectInset([self thumb], -14, -13), [touch locationInView:self]) && ([super beginTrackingWithTouch:touch withEvent:event] || YES);
}

- (void)drawRect:(CGRect)rect {
    const CGRect t = [self thumb];
    const CGFloat y = (self.bounds.size.height - 4) / 2, left = CGRectGetMinX(t) - 3, from = CGRectGetMaxX(t) + 3, w = self.bounds.size.width;
    [ipdRGB(IPD_BLUE) setFill];
    if (left > 0) [[UIBezierPath bezierPathWithRoundedRect:CGRectMake(0, y, left, 4) cornerRadius:MIN(2, left / 2)] fill];
    [ipdRGB(0x506078) setFill];
    if (from < w) [[UIBezierPath bezierPathWithRoundedRect:CGRectMake(from, y, w - from, 4) cornerRadius:MIN(2, (w - from) / 2)] fill];
}

@end

@implementation IPDMaskField {
    IPDMask _mask;
    UILabel *_rest;
}

- (instancetype)initWithFrame:(CGRect)f mask:(IPDMask)mask font:(UIFont *)font {
    if ((self = [super initWithFrame:f])) {
        _mask = mask;
        self.defaultTextAttributes = @{NSFontAttributeName: font, NSForegroundColorAttributeName: UIColor.whiteColor, NSKernAttributeName: mask == IPDMaskCode ? @3 : @0};
        self.tintColor = ipdRGB(0x62b8ff);
        self.keyboardAppearance = UIKeyboardAppearanceDark;
        self.autocorrectionType = UITextAutocorrectionTypeNo;
        _rest = [UILabel new];
        _rest.isAccessibilityElement = NO;
        [self addSubview:_rest];
        [self showRest];
    }
    return self;
}

- (CGFloat)wide:(NSString *)s { return [s sizeWithAttributes:@{NSFontAttributeName: self.font, NSKernAttributeName: _mask == IPDMaskCode ? @3 : @0}].width; }

- (CGFloat)start {
    const CGFloat w = self.bounds.size.width;
    if (_mask == IPDMaskCode) return floor((w - [self wide:@"000 000"]) / 2);
    return floor(w - [self wide:[self.text ?: @"" stringByAppendingString:_rest.text ?: @""]] - 2); // at the right edge, as the port under it; 2: the caret
}

- (CGRect)textRectForBounds:(CGRect)b { CGFloat x = [self start]; return CGRectMake(x, 0, b.size.width - x, b.size.height); }
- (CGRect)editingRectForBounds:(CGRect)b { return [self textRectForBounds:b]; }

- (void)setText:(NSString *)text {
    [super setText:text];
    [self showRest];
}

- (void)showRest {
    if (!_rest) return;
    char out[16];
    NSString *now = self.text ?: @"", *rest;
    if (_mask == IPDMaskCode) rest = @(ipd_code_mask(now.UTF8String, out));
    else { ipd_address_rest(now.UTF8String, out); rest = @(out); }
    _rest.attributedText = [[NSAttributedString alloc] initWithString:rest attributes:@{NSFontAttributeName: self.font, NSKernAttributeName: _mask == IPDMaskCode ? @3 : @0, NSForegroundColorAttributeName: ipdRGB(0x647285)}];
    [self setNeedsLayout];
}

- (void)layoutSubviews {
    [super layoutSubviews];
    _rest.frame = CGRectMake([self start] + [self wide:self.text ?: @""], 0, ceil([self wide:_rest.text ?: @""]) + 1, self.bounds.size.height);
}

- (void)change:(NSRange)range to:(NSString *)s {
    NSString *now = self.text ?: @"";
    if (NSMaxRange(range) > now.length) return;
    NSString *raw = [now stringByReplacingCharactersInRange:range withString:s];
    NSUInteger caret = range.location + s.length;
    if (_mask == IPDMaskCode) {
        char out[8], before[8];
        ipd_code_mask([raw substringToIndex:caret].UTF8String, before);
        ipd_code_mask(raw.UTF8String, out);
        // more than fits: in the middle it would push out the last digits, typed or pasted alike
        NSUInteger digits = 0;
        for (NSUInteger i = 0; i < raw.length; i++) digits += [raw characterAtIndex:i] >= '0' && [raw characterAtIndex:i] <= '9';
        if (s.length && digits > 6 && (NSMaxRange(range) < now.length || self.complete) && range.length < now.length) return;
        [self put:@(out) caret:strlen(before)];
        return;
    }
    if (s.length > 1) { // pasted: as it is, never bent into another address
        NSCharacterSet *blank = NSCharacterSet.whitespaceAndNewlineCharacterSet;
        NSString *tail = [now substringFromIndex:NSMaxRange(range)]; // the caret stays after what was pasted
        raw = [[now substringToIndex:range.location] stringByAppendingString:[s stringByTrimmingCharactersInSet:blank]];
        caret = raw.length;
        raw = [raw stringByAppendingString:tail];
        if (raw.length > 40) return;
        [self put:raw caret:caret];
        return;
    }
    if (!ipd_address_draft(now.UTF8String)) { [self put:raw caret:caret]; return; } // something pasted: corrected by hand
    if (s.length && caret == raw.length) {
        char out[16];
        ipd_address_mask(raw.UTF8String, out);
        [self put:@(out) caret:strlen(out)];
        return;
    }
    // inside the address, or a deletion: only what leaves it one (a dot between two long parts stays)
    if ([s isEqualToString:@","]) raw = [now stringByReplacingCharactersInRange:range withString:@"."];
    if (ipd_address_draft(raw.UTF8String)) [self put:raw caret:caret];
    else if (!s.length) [self put:now caret:caret];
}

- (BOOL)complete {
    char out[8];
    return _mask == IPDMaskCode ? !*ipd_code_mask((self.text ?: @"").UTF8String, out) : self.text.length > 0;
}

- (void)put:(NSString *)text caret:(NSUInteger)at {
    self.text = text;
    UITextPosition *p = [self positionFromPosition:self.beginningOfDocument offset:(NSInteger)MIN(at, text.length)];
    if (p) self.selectedTextRange = [self textRangeFromPosition:p toPosition:p];
}
@end
