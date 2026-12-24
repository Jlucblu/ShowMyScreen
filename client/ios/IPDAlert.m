#import "IPDAlert.h"
#import "IPDMenuViews.h"

static const CGFloat kWide = 420, kSide = 24, kTall = 48;

@interface IPDAlert () <UITextFieldDelegate>
@end

@implementation IPDAlert {
    UIView *_card;
    UILabel *_head, *_bad, *_text;
    IPDMaskField *_code;
    NSMutableArray<UIButton *> *_buttons;
    NSMutableArray<void (^)(void)> *_actions;
    NSInteger _main;   // the button Return stands for
    CGFloat _covered;  // by the keyboard
    BOOL _answered;
    NSString *_title;
    __weak UIView *_over;
}

static NSMutableArray<IPDAlert *> *gOpen; // in the order asked
static IPDAlert *gShown;
static void (^gOnAsking)(BOOL);

+ (IPDAlert *)shown { return gShown; }
+ (BOOL)asking { return gShown && !gShown.yields; }
+ (void)setOnAsking:(void (^)(BOOL))block { gOnAsking = [block copy]; }

+ (instancetype)alertWithTitle:(NSString *)title message:(NSString *)message {
    IPDAlert *a = [self new];
    a->_title = [title copy];
    a.message = message;
    return a;
}

- (instancetype)initWithFrame:(CGRect)frame {
    if ((self = [super initWithFrame:frame])) {
        self.backgroundColor = [UIColor colorWithWhite:0 alpha:0.45]; // the picture goes on behind it
        self.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
        self.accessibilityViewIsModal = YES;
        _buttons = [NSMutableArray array];
        _actions = [NSMutableArray array];
        _main = -1;
        _card = [UIView new];
        _card.backgroundColor = ipdRGB(0x222a37);
        _card.layer.cornerRadius = 24;
        _card.layer.borderWidth = 1; // over the menu, which has the same colour
        _card.layer.borderColor = [UIColor colorWithWhite:1 alpha:0.1].CGColor;
        [self addSubview:_card];
        _head = [self label:22 weight:UIFontWeightSemibold color:UIColor.whiteColor];
        _bad = [self label:17 weight:UIFontWeightMedium color:ipdRGB(0xff6b62)];
        _text = [self label:17 weight:UIFontWeightRegular color:ipdRGB(0xbcbcbc)];
        _text.font = [UIFont monospacedDigitSystemFontOfSize:17 weight:UIFontWeightRegular]; // a countdown stands still
        [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(keyboardMoved:) name:UIKeyboardWillChangeFrameNotification object:nil];
    }
    return self;
}

- (UILabel *)label:(CGFloat)size weight:(UIFontWeight)weight color:(UIColor *)color {
    UILabel *l = [UILabel new];
    l.font = [UIFont systemFontOfSize:size weight:weight];
    l.textColor = color;
    l.textAlignment = NSTextAlignmentCenter;
    l.numberOfLines = 0;
    [_card addSubview:l];
    return l;
}

- (void)setMessage:(NSString *)message {
    _message = [message copy];
    [self setNeedsLayout];
}

- (void)setProblem:(NSString *)problem {
    _problem = [problem copy];
    [self setNeedsLayout];
}

#pragma mark - one at a time

- (void)askIn:(UIView *)over {
    if (_answered || [gOpen containsObject:self]) return;
    if (!gOpen) gOpen = [NSMutableArray array];
    _over = over;
    [gOpen addObject:self];
    [IPDAlert arrange];
}

- (void)close {
    _answered = YES;
    if (![gOpen containsObject:self]) return;
    [gOpen removeObject:self];
    [IPDAlert arrange];
}

+ (void)arrange {
    IPDAlert *next = nil;
    for (IPDAlert *a in gOpen) if (!a.yields) { next = a; break; }
    if (!next) next = gOpen.firstObject;
    if (next == gShown) return;
    IPDAlert *before = gShown;
    const BOOL was = self.asking;
    gShown = next;
    if (self.asking && gOnAsking) gOnAsking(YES);
    [before leave];
    [next enter];
    if (was && !self.asking && gOnAsking) gOnAsking(NO);
}

- (void)enter {
    self.frame = _over.bounds;
    if (!self.superview) self.alpha = 0;
    [_over addSubview:self]; // on top, also when it is still fading out
    [self layoutIfNeeded];
    // a keyboard typing into something under the question would go on doing so, and cover it
    if (_code) [_code becomeFirstResponder];
    else [UIApplication.sharedApplication sendAction:@selector(resignFirstResponder) to:nil from:nil forEvent:nil];
    [UIView animateWithDuration:0.2 delay:0 options:UIViewAnimationOptionBeginFromCurrentState | UIViewAnimationOptionAllowUserInteraction
                     animations:^{ self.alpha = 1; } completion:nil];
    UIAccessibilityPostNotification(UIAccessibilityScreenChangedNotification, _code ?: _head);
}

- (void)leave {
    [_code resignFirstResponder];
    [UIView animateWithDuration:0.2 delay:0 options:UIViewAnimationOptionBeginFromCurrentState animations:^{ self.alpha = 0; }
                     completion:^(BOOL done) { if (gShown != self) [self removeFromSuperview]; }];
}

- (NSString *)typed { return _code.text; }

- (void)addButton:(NSString *)title kind:(IPDAlertKind)kind action:(void (^)(void))action {
    UIButton *b = [UIButton buttonWithType:UIButtonTypeCustom];
    [b setTitle:title forState:UIControlStateNormal];
    [b setTitleColor:kind == IPDAlertMain ? ipdRGB(0x62b8ff) : kind == IPDAlertDanger ? ipdRGB(0xff6b62) : UIColor.whiteColor forState:UIControlStateNormal];
    b.titleLabel.font = [UIFont systemFontOfSize:18 weight:kind == IPDAlertMain ? UIFontWeightSemibold : UIFontWeightRegular];
    b.titleLabel.adjustsFontSizeToFitWidth = YES;
    b.titleLabel.minimumScaleFactor = 0.7;
    b.backgroundColor = ipdRGB(0x324155);
    b.layer.cornerRadius = kTall / 2;
    b.tag = (NSInteger)_buttons.count;
    if (kind == IPDAlertMain) _main = b.tag;
    [b addTarget:self action:@selector(pressIn:) forControlEvents:UIControlEventTouchDown | UIControlEventTouchDragEnter];
    [b addTarget:self action:@selector(pressOut:) forControlEvents:UIControlEventTouchUpInside | UIControlEventTouchUpOutside | UIControlEventTouchDragExit | UIControlEventTouchCancel];
    [b addTarget:self action:@selector(answer:) forControlEvents:UIControlEventTouchUpInside];
    [_buttons addObject:b];
    [_actions addObject:action ?: ^{}];
    [_card addSubview:b];
    [self checkCode];
}

- (void)pressIn:(UIButton *)b { ipdPress(b, YES, ipdRGB(0x4a5d76), nil); }
- (void)pressOut:(UIButton *)b { ipdPress(b, NO, nil, ipdRGB(0x324155)); }

- (void)answer:(UIButton *)b {
    if (_answered || gShown != self) return; // closed, or fading out under another question
    if (b.tag == _main && self.check && !self.check()) return;
    _answered = YES;
    // now, not once it has faded out: a timeout or the timer's last second must not come in between
    _actions[(NSUInteger)b.tag]();
    [self close];
}

- (void)askAgain:(NSString *)problem {
    self.problem = problem;
    _code.text = @"";
    [self checkCode];
}

- (void)askCode {
    _code = [[IPDMaskField alloc] initWithFrame:CGRectMake(0, 0, kWide - 2 * kSide, 60) mask:IPDMaskCode font:[UIFont monospacedDigitSystemFontOfSize:32 weight:UIFontWeightRegular]];
    _code.backgroundColor = ipdRGB(0x1a212c);
    _code.layer.cornerRadius = 16;
    _code.keyboardType = UIKeyboardTypeNumberPad;
    _code.returnKeyType = UIReturnKeyGo;
    _code.accessibilityLabel = _title;
    _code.delegate = self;
    [_card addSubview:_code];
    [self checkCode];
}

- (BOOL)textField:(UITextField *)f shouldChangeCharactersInRange:(NSRange)r replacementString:(NSString *)s {
    [_code change:r to:s];
    [self checkCode];
    return NO;
}

- (void)checkCode {
    if (!_code || _main < 0) return;
    UIButton *b = _buttons[(NSUInteger)_main];
    b.enabled = _code.complete;
    b.alpha = b.enabled ? 1 : 0.4;
}

- (BOOL)textFieldShouldReturn:(UITextField *)f {
    if (_main >= 0 && _code.complete) [self answer:_buttons[(NSUInteger)_main]];
    return NO;
}

- (void)keyboardMoved:(NSNotification *)n {
    if (!self.window) { // not in the window yet: the screen is what it will fill
        CGRect kb = [n.userInfo[UIKeyboardFrameEndUserInfoKey] CGRectValue];
        _covered = MAX(0, UIScreen.mainScreen.bounds.size.height - kb.origin.y);
        [self setNeedsLayout];
        return;
    }
    CGRect kb = [self convertRect:[n.userInfo[UIKeyboardFrameEndUserInfoKey] CGRectValue] fromView:nil];
    _covered = kb.size.height < 1 ? 0 : MAX(0, CGRectGetMaxY(self.bounds) - kb.origin.y);
    [UIView animateWithDuration:[n.userInfo[UIKeyboardAnimationDurationUserInfoKey] doubleValue] animations:^{
        [self setNeedsLayout];
        [self layoutIfNeeded];
    }];
}

- (void)layoutSubviews {
    [super layoutSubviews];
    const CGFloat w = kWide - 2 * kSide;
    CGFloat y = kSide;
    _head.text = _title;
    _bad.text = self.problem;
    _text.text = self.message;
    for (UILabel *l in @[_head, _bad, _text]) {
        CGFloat h = l.text.length ? ceil([l sizeThatFits:CGSizeMake(w, 1e4)].height) : 0;
        l.frame = CGRectMake(kSide, y, w, h);
        if (h) y += h + 10;
    }
    y += 10;
    if (_code) { _code.frame = CGRectMake(kSide, y, w, 60); y += 60 + 20; }
    const NSUInteger n = MAX((NSUInteger)1, _buttons.count);
    const CGFloat each = (w - 12 * (n - 1)) / n;
    for (NSUInteger i = 0; i < _buttons.count; i++) _buttons[i].frame = CGRectMake(kSide + (each + 12) * i, y, each, kTall);
    y += kTall + kSide;
    const CGSize b = self.bounds.size;
    _card.frame = CGRectMake(floor((b.width - kWide) / 2), MAX(12, floor((b.height - _covered - y) / 2)), kWide, y);
}

@end
