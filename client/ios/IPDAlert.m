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
}

+ (instancetype)alertWithTitle:(NSString *)title message:(NSString *)message {
    IPDAlert *a = [self new];
    a.title = title;
    a.message = message;
    return a;
}

- (instancetype)init {
    if ((self = [super init])) {
        self.modalPresentationStyle = UIModalPresentationOverFullScreen; // the picture goes on behind it
        self.modalTransitionStyle = UIModalTransitionStyleCrossDissolve;
        _buttons = [NSMutableArray array];
        _actions = [NSMutableArray array];
        _main = -1;
        _card = [UIView new];
        _card.backgroundColor = ipdRGB(0x222a37);
        _card.layer.cornerRadius = 24;
        _card.layer.borderWidth = 1; // over the menu, which has the same colour
        _card.layer.borderColor = [UIColor colorWithWhite:1 alpha:0.1].CGColor;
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

- (void)viewDidLoad {
    [super viewDidLoad];
    self.view.backgroundColor = [UIColor colorWithWhite:0 alpha:0.45];
    self.view.accessibilityViewIsModal = YES;
    [self.view addSubview:_card];
}

- (void)setMessage:(NSString *)message {
    _message = [message copy];
    if (self.isViewLoaded) [self.view setNeedsLayout];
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
    if (_answered) return;
    _answered = YES;
    void (^action)(void) = _actions[(NSUInteger)b.tag];
    UIViewController *under = self.presentingViewController;
    if (under) [under dismissViewControllerAnimated:YES completion:action];
    else action();
}

- (void)askCode {
    _code = [[IPDMaskField alloc] initWithFrame:CGRectMake(0, 0, kWide - 2 * kSide, 60) mask:IPDMaskCode font:[UIFont monospacedDigitSystemFontOfSize:32 weight:UIFontWeightRegular]];
    _code.backgroundColor = ipdRGB(0x1a212c);
    _code.layer.cornerRadius = 16;
    _code.keyboardType = UIKeyboardTypeNumberPad;
    _code.returnKeyType = UIReturnKeyGo;
    _code.accessibilityLabel = self.title;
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

- (void)viewWillAppear:(BOOL)animated {
    [super viewWillAppear:animated];
    // a keyboard typing into something under the question would go on doing so, and cover it
    if (!_code) [UIApplication.sharedApplication sendAction:@selector(resignFirstResponder) to:nil from:nil forEvent:nil];
    [_code becomeFirstResponder];
}

- (void)viewDidAppear:(BOOL)animated {
    [super viewDidAppear:animated];
    if (_code && !_code.isFirstResponder) [_code becomeFirstResponder];
    UIAccessibilityPostNotification(UIAccessibilityScreenChangedNotification, _code ?: _head);
}

- (void)viewWillDisappear:(BOOL)animated {
    [super viewWillDisappear:animated];
    [_code resignFirstResponder];
}

- (void)keyboardMoved:(NSNotification *)n {
    if (!self.isViewLoaded || !self.view.window) { // not in the window yet: the screen is what it will fill
        CGRect kb = [n.userInfo[UIKeyboardFrameEndUserInfoKey] CGRectValue];
        _covered = MAX(0, UIScreen.mainScreen.bounds.size.height - kb.origin.y);
        if (self.isViewLoaded) [self.view setNeedsLayout];
        return;
    }
    CGRect kb = [self.view convertRect:[n.userInfo[UIKeyboardFrameEndUserInfoKey] CGRectValue] fromView:nil];
    _covered = kb.size.height < 1 ? 0 : MAX(0, CGRectGetMaxY(self.view.bounds) - kb.origin.y);
    [UIView animateWithDuration:[n.userInfo[UIKeyboardAnimationDurationUserInfoKey] doubleValue] animations:^{
        [self.view setNeedsLayout];
        [self.view layoutIfNeeded];
    }];
}

- (void)viewDidLayoutSubviews {
    [super viewDidLayoutSubviews];
    const CGFloat w = kWide - 2 * kSide;
    CGFloat y = kSide;
    _head.text = self.title;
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
    const CGSize b = self.view.bounds.size;
    _card.frame = CGRectMake(floor((b.width - kWide) / 2), MAX(12, floor((b.height - _covered - y) / 2)), kWide, y);
}

- (BOOL)prefersStatusBarHidden { return YES; }
- (UIInterfaceOrientationMask)supportedInterfaceOrientations { return UIInterfaceOrientationMaskLandscape; }
@end
