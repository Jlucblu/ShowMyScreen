#import "IPDMenuViews.h"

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
    [super setHighlighted:on];
    self.backgroundColor = on && self.action ? [UIColor colorWithWhite:1 alpha:0.08] : UIColor.clearColor;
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
    [super setHighlighted:on];
    self.backgroundColor = on ? [ipdRGB(IPD_BLUE) colorWithAlphaComponent:0.26] : UIColor.clearColor;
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
