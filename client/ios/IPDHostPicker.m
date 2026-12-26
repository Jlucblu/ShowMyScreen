#import "IPDHostPicker.h"
#import "IPDMenuViews.h"
#import "IPDSecure.h"
#import "IPDIcons.h"
#import "IPDSleepTimer.h"
#import "IPDStatsLine.h"
#import "IPDAddress.h"
#import "IPDPanel.h"
#import <arpa/inet.h>
#import <objc/runtime.h>
#import <sys/sysctl.h>

#define T(s) NSLocalizedString(s, nil)

static const CGFloat kWidth = 560, kHeight = 440, kHead = 72, kNav = 55, kMostBody = 585, kFoot = 18; // kFoot: the space under a page's last row
static const int kHostPort = 47801; // the host's, offered on the "By address" page

@interface IPDHostPicker () <NSNetServiceBrowserDelegate, NSNetServiceDelegate, UITextFieldDelegate, UIScrollViewDelegate>
@end

@implementation IPDHostPicker {
    UIControl *_head; // the computer's name: opens the computers
    UIView *_dot;
    UILabel *_name, *_link, *_headMore, *_pageTitle;
    UIButton *_done, *_back;
    IPDMenuBody *_body;
    IPDMenuBody *_list; // the computers, scrolling on their own inside the body
    UIView *_into;      // where a new row goes: the body or the list
    UIView *_more;      // the fade at the list's end
    IPDMenuTabs *_tabs;
    CGFloat _y;       // where the next row of the page being built goes
    NSMutableArray<IPDMenuRow *> *_rows;
    IPDMenuCard *_modeCard, *_rateCard;
    UILabel *_preview;
    IPDMaskField *_ip;
    UITextField *_port;
    UILabel *_hint;   // under them
    NSString *_ipDraft, *_portDraft; // what they held when the page was last built
    NSTimeInterval _typedAt; // the address page was opened or typed in
    BOOL _wasChoosing;
    NSString *_listed;       // the computers as the page shows them
    BOOL _stale;             // the message changed since
    BOOL _late;              // a rebuild waits for the finger to go
    BOOL _failed;            // the message says what went wrong: shown red
    BOOL _byAddress;         // the message is about the address on the address page: a failure is told only there
    BOOL _dialedAddress;     // the connection under way is to a typed address, wherever the menu has gone since
    unsigned _taps;          // a tap whose pick was dropped meanwhile does nothing
    BOOL _tapped;            // a computer was tapped just now: its row stays lit for a moment before the page changes
    IPDMenuPage _page;
    NSMutableArray<NSNumber *> *_trail; // the pages to go back to
    NSInteger _tab;
    int _rate, _rateBars;
    IPDSpeedDial *_dial; // the mode card's icon
    NSArray<NSNumber *> *_rateSteps;
    IPDStatsLine _now; // the statistics line, taken apart
    BOOL _haveNow;
    NSMutableArray<NSArray<NSString *> *> *_events; // time, text; newest first
    NSNetServiceBrowser *_browser;
    NSMutableArray<NSNetService *> *_services;
    NSNetService *_pending; // the one the user tapped, being resolved
}

- (instancetype)initWithFrame:(CGRect)frame {
    if ((self = [super initWithFrame:frame])) {
        self.backgroundColor = ipdRGB(0x222a37);
        self.layer.cornerRadius = 24;
        self.clipsToBounds = YES;
        _services = [NSMutableArray array];
        _trail = [NSMutableArray array];
        _rows = [NSMutableArray array];
        _events = [NSMutableArray array];
        _page = IPDMenuComputers;
        _displayMode = _audioMode = -1;
        _panelSide = IPD_SIDE_NEAREST;
        _pointerSpeed = 0.5f;
        _overlayItems = IPDOverlayAll;
        _autoReturn = YES;

        _head = [[UIControl alloc] initWithFrame:CGRectMake(0, 0, kWidth - 132, kHead)];
        [_head addTarget:self action:@selector(headTapped) forControlEvents:UIControlEventTouchUpInside];
        [_head addTarget:self action:@selector(headIn) forControlEvents:UIControlEventTouchDown | UIControlEventTouchDragEnter];
        [_head addTarget:self action:@selector(headOut) forControlEvents:UIControlEventTouchUpInside | UIControlEventTouchUpOutside |
                                                                         UIControlEventTouchDragExit | UIControlEventTouchCancel];
        [self addSubview:_head];
        _dot = [[UIView alloc] initWithFrame:CGRectMake(24, 24, 11, 11)];
        _dot.backgroundColor = ipdRGB(IPD_MENU_GREEN);
        _dot.layer.cornerRadius = 5.5;
        _dot.userInteractionEnabled = NO;
        [_head addSubview:_dot];
        _name = [self label:24 weight:UIFontWeightSemibold color:UIColor.whiteColor in:_head];
        _link = [self label:15 weight:UIFontWeightRegular color:ipdRGB(0xbfbfbf) in:_head];
        _headMore = [self label:26 weight:UIFontWeightLight color:ipdRGB(0xb6b6bc) in:_head];
        _headMore.text = @"›";
        _name.frame = CGRectMake(44, 13, kWidth - 132 - 44 - 30, 30);
        _link.frame = CGRectMake(44, 43, kWidth - 132 - 44 - 30, 19);
        _headMore.frame = CGRectMake(kWidth - 132 - 16, 18, 16, 32);
        _head.isAccessibilityElement = YES;
        _head.accessibilityTraits = UIAccessibilityTraitButton;

        _pageTitle = [self label:24 weight:UIFontWeightSemibold color:UIColor.whiteColor in:self];
        _pageTitle.textAlignment = NSTextAlignmentCenter;
        _pageTitle.adjustsFontSizeToFitWidth = YES;
        _back = [self button:T(@"‹ Back") bold:NO action:@selector(goBack)];
        _done = [self button:T(@"Close") bold:YES action:@selector(close)];

        _body = [IPDMenuBody new];
        _body.indicatorStyle = UIScrollViewIndicatorStyleWhite;
        [self addSubview:_body];
        _into = _body;

        _tabs = [[IPDMenuTabs alloc] initWithTitles:@[T(@"Broadcast"), T(@"Control"), T(@"Details")]
                                              icons:@[^(CGContextRef c, CGFloat s, CGColorRef color) { ipd_icon_display(c, s, color); },
                                                      ^(CGContextRef c, CGFloat s, CGColorRef color) { ipd_icon_trackpad(c, s, color); },
                                                      ^(CGContextRef c, CGFloat s, CGColorRef color) { ipd_icon_stats(c, s, color); }]];
        _tabs.frame = CGRectMake(20, kHeight - 16 - 64, kWidth - 40, 64);
        __weak IPDHostPicker *w = self;
        _dial = [[IPDSpeedDial alloc] initWithSize:44 show:^(UIImage *img) { IPDHostPicker *s = w; if (s) s->_modeCard.icon.image = img; }];
        _tabs.onSelect = ^(NSInteger i) { [w selectTab:i]; };
        [self addSubview:_tabs];
        [self rebuild];
    }
    return self;
}

- (UILabel *)label:(CGFloat)size weight:(UIFontWeight)weight color:(UIColor *)color in:(UIView *)view {
    UILabel *l = [UILabel new];
    l.font = [UIFont systemFontOfSize:size weight:weight];
    l.textColor = color;
    [view addSubview:l];
    return l;
}

- (UIButton *)button:(NSString *)title bold:(BOOL)bold action:(SEL)action {
    UIButton *b = [UIButton buttonWithType:UIButtonTypeSystem];
    [b setTitle:title forState:UIControlStateNormal];
    [b setTitleColor:ipdRGB(IPD_BLUE) forState:UIControlStateNormal];
    b.titleLabel.font = [UIFont systemFontOfSize:17 weight:bold ? UIFontWeightSemibold : UIFontWeightRegular];
    [b addTarget:self action:action forControlEvents:UIControlEventTouchUpInside];
    [b addTarget:self action:@selector(pressIn:) forControlEvents:UIControlEventTouchDown | UIControlEventTouchDragEnter];
    [b addTarget:self action:@selector(pressOut:) forControlEvents:UIControlEventTouchUpInside | UIControlEventTouchUpOutside |
                                                                   UIControlEventTouchDragExit | UIControlEventTouchCancel];
    [self addSubview:b];
    return b;
}

// the light fills the button's end of the header, as it does the computer's name next to it
- (void)pressIn:(UIButton *)b { ipdPress(b, YES, [UIColor colorWithWhite:1 alpha:0.12], nil); }
- (void)pressOut:(UIButton *)b { ipdPress(b, NO, nil, UIColor.clearColor); }

#pragma mark - pages

- (NSString *)titleOf:(IPDMenuPage)page {
    switch (page) {
        case IPDMenuComputers: return T(@"Computers");
        case IPDMenuManual: return T(@"By address");
        case IPDMenuTrusted: return T(@"Trusted computers");
        case IPDMenuQuality: return T(@"Broadcast quality");
        case IPDMenuTimer: return T(@"Disconnect timer");
        case IPDMenuPosition: return T(@"Panel position");
        case IPDMenuGestures: return T(@"Control and gestures");
        case IPDMenuIndicators: return T(@"Indicators");
        case IPDMenuDiagnostics: return T(@"Diagnostics");
        case IPDMenuLog: return T(@"Connection log");
        case IPDMenuAbout: return T(@"About");
        case IPDMenuLicenses: return T(@"Licenses");
        default: return @"ShowMyScreen";
    }
}

- (void)openPage:(IPDMenuPage)page {
    if (page == IPDMenuControls) { _tab = 1; page = IPDMenuHome; }
    [_trail removeAllObjects];
    _page = self.connected ? page : IPDMenuComputers;
    [self rebuild];
}

- (void)go:(IPDMenuPage)page {
    if (page == _page) return;
    if (page == IPDMenuManual) { _typedAt = NSDate.timeIntervalSinceReferenceDate; _byAddress = NO; }
    [_trail addObject:@(_page)];
    _page = page;
    [self rebuild];
    if (page == IPDMenuManual) [_ip becomeFirstResponder]; // there is only an address to type
}

- (void)goBack {
    [self endEditing:YES];
    if (!_trail.count) { [self close]; return; }
    if (_page == IPDMenuManual) [self dropAddressFailure]; // read already
    _page = (IPDMenuPage)_trail.lastObject.integerValue;
    [_trail removeLastObject];
    [self rebuild];
}

- (void)close { if (self.connected) self.hidden = YES; }
- (void)headTapped { [self go:IPDMenuComputers]; }
- (void)headIn { ipdPress(_head, YES, [UIColor colorWithWhite:1 alpha:0.12], nil); }
- (void)headOut { ipdPress(_head, NO, nil, UIColor.clearColor); }

- (void)selectTab:(NSInteger)i {
    _tab = i;
    [self rebuild];
}

// Builds the shown page anew. Its values change without this (refresh), so a tap or a drag is not cut short.
- (void)rebuild {
    if (self.hidden) return;
    // the page (and tab) the body holds: the same one keeps its scroll position
    NSInteger shown = _page * 10 + (_page == IPDMenuHome ? _tab : 0);
    CGPoint offset = _body.tag == shown + 1 ? _body.contentOffset : CGPointZero;
    const CGFloat listed = _body.tag == shown + 1 ? _list.contentOffset.y : 0;
    UITextField *typing = _ip.isFirstResponder ? _ip : _port.isFirstResponder ? _port : nil;
    const BOOL typingPort = typing && typing == _port;
    if (_ip) { _ipDraft = _ip.text; _portDraft = _port.text; }
    for (UIView *v in _body.subviews.copy) [v removeFromSuperview];
    [_rows removeAllObjects];
    _modeCard = _rateCard = nil;
    _preview = nil;
    _list = nil;
    _more = nil;
    _ip = nil;
    _port = nil;
    _hint = nil;
    _y = 0;
    BOOL home = _page == IPDMenuHome;
    _head.hidden = _tabs.hidden = !home;
    _pageTitle.hidden = home;
    _back.hidden = home || !_trail.count;
    _done.hidden = !self.connected;
    [UIView performWithoutAnimation:^{ // a system button would fade from the one title to the other
        [self->_done setTitle:home ? T(@"Close") : T(@"Done") forState:UIControlStateNormal];
        [self->_done layoutIfNeeded];
    }];
    _pageTitle.text = [self titleOf:_page];
    _tabs.selected = _tab;
    CGFloat height = kHeight;
    if (home) {
        _done.frame = CGRectMake(kWidth - 132, 0, 132, kHead); // from the name's right edge
        _body.frame = CGRectMake(0, kHead, kWidth, kHeight - kHead - 80);
        if (_tab == 0) [self buildBroadcast];
        else if (_tab == 1) [self buildControl];
        else [self buildDetails];
        _body.contentSize = CGSizeMake(kWidth, _y);
    } else {
        _back.frame = CGRectMake(0, 0, 120, kNav);
        _done.frame = CGRectMake(kWidth - 120, 0, 120, kNav);
        _pageTitle.frame = CGRectMake(120, 0, kWidth - 240, kNav);
        [self buildPage];
        _y += kFoot;
        _body.frame = CGRectMake(0, kNav, kWidth, MIN(_y, [self mostBody]));
        _body.contentSize = CGSizeMake(kWidth, _y);
        height = kNav + _body.frame.size.height;
    }
    _body.tag = shown + 1;
    _body.contentOffset = CGPointMake(0, MAX(0, MIN(offset.y, _body.contentSize.height - _body.bounds.size.height)));
    [_body flashScrollIndicators];
    if (_list) {
        _list.contentOffset = CGPointMake(0, MAX(0, MIN(listed, _list.contentSize.height - _list.bounds.size.height)));
        [self scrollViewDidScroll:_list];
        [_list flashScrollIndicators];
    }
    self.bounds = CGRectMake(0, 0, kWidth, height); // the center stays
    _listed = [self listing];
    _stale = NO;
    [self refresh];
    if (typing && _ip) [typingPort ? _port : _ip becomeFirstResponder];
    [self checkChoosing];
}

// A finger is on the page: a rebuild now would take its control away.
- (BOOL)touched {
    if (_tapped || _body.tracking || _body.dragging || _body.decelerating) return YES;
    if (_list.tracking || _list.dragging || _list.decelerating) return YES;
    for (IPDMenuRow *r in _rows) {
        if (r.tracking) return YES;
        if ([r.control isKindOfClass:UIControl.class] && ![r.control isKindOfClass:UITextField.class] && ((UIControl *)r.control).tracking) return YES;
    }
    return NO;
}

// The computers found and connected, in one line: the page is built anew only when it changes.
- (NSString *)listing {
    NSMutableString *s = [NSMutableString stringWithFormat:@"%d|%d|%@|%@", self.connected, self.usb, self.connectedName, [self linkLine]];
    for (NSNetService *x in _services) [s appendFormat:@"|%@ %@ %@ %d", x.name, address(x), x.TXTRecordData ? @"t" : @"", [self isPaired:x]];
    return s;
}

// Puts the current values into the page as it stands.
- (void)refresh {
    if (self.hidden) return;
    _name.text = self.connectedName ?: @"";
    _link.text = [self linkLine];
    _head.accessibilityLabel = [NSString stringWithFormat:@"%@, %@", _name.text, _link.text];
    if (_modeCard) {
        _modeCard.value.text = [self modeName:self.streamMode];
        _modeCard.sub.text = [self streamSize];
        [_dial turnTo:needle(self.streamMode) animated:YES];
        [_modeCard setNeedsLayout];
    }
    if (_rateCard && _rate) {
        _rateCard.value.text = [NSString stringWithFormat:_rateBars ? T(@"Auto · %d Mbit/s") : T(@"%d Mbit/s"), _rate];
        _rateCard.sub.text = _haveNow ? [NSString stringWithFormat:T(@"Now %@ Mbit/s"), tenths(_now.mbps)] : nil;
        _rateCard.icon.image = [self rateIcon];
        [_rateCard setNeedsLayout];
    }
    for (IPDMenuRow *r in _rows) if (r.refresh) { r.refresh(r); [r setNeedsLayout]; }
    if (_preview) _preview.attributedText = self.overlayPreview ? self.overlayPreview() : nil;
}

- (void)computersChanged {
    if (self.hidden) return;
    if (_page != IPDMenuComputers) { [self refresh]; return; }
    if (!_stale && [_listed isEqualToString:[self listing]]) return;
    if (![self touched]) { [self rebuild]; return; }
    if (_late) return;
    _late = YES;
    __weak IPDHostPicker *w = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 300 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
        IPDHostPicker *s = w;
        if (!s) return;
        s->_late = NO;
        [s computersChanged];
    });
}

- (void)reloadPage { [self rebuild]; }

// The user is picking a computer: the automatic return must not take the page away. Bounded: a page left
// open does not keep the iPad from its computer for long.
- (BOOL)choosing {
    if (self.hidden) return NO;
    return _pending != nil || (_page == IPDMenuManual && NSDate.timeIntervalSinceReferenceDate - _typedAt < 120);
}

- (BOOL)resolving { return _pending != nil; }

- (void)checkChoosing {
    BOOL now = self.choosing;
    if (now == _wasChoosing) return;
    _wasChoosing = now;
    if (self.onChoosing) self.onChoosing();
}

#pragma mark - what the pages are made of

- (IPDMenuRow *)row:(NSString *)title value:(NSString *(^)(void))value action:(void (^)(void))action {
    const BOOL home = _page == IPDMenuHome;
    IPDMenuRow *r = [[IPDMenuRow alloc] initWithFrame:CGRectMake(0, _y, kWidth, home ? 56 : 45)];
    r.title.text = title;
    if (home) r.inset = 28;
    r.action = action;
    r.line = !home || _y > 0;
    if (!action) r.value.textColor = ipdRGB(0xbcbcbc);
    if (value) r.refresh = ^(IPDMenuRow *row) { row.value.text = value(); };
    [_into addSubview:r];
    [_rows addObject:r];
    _y += r.frame.size.height;
    return r;
}

- (IPDMenuRow *)info:(NSString *)title value:(NSString *(^)(void))value { return [self row:title value:value action:nil]; }

- (IPDMenuRow *)link:(IPDMenuPage)page value:(NSString *(^)(void))value {
    __weak IPDHostPicker *w = self;
    IPDMenuRow *r = [self row:[self titleOf:page] value:value action:^{ [w go:page]; }];
    r.more = YES;
    return r;
}

- (IPDMenuRow *)toggle:(NSString *)title on:(BOOL (^)(void))on action:(void (^)(void))action {
    IPDMenuRow *r = [self row:title value:nil action:nil];
    UISwitch *s = [UISwitch new];
    s.onTintColor = ipdRGB(IPD_MENU_GREEN);
    s.backgroundColor = s.tintColor = ipdRGB(0x626266);
    s.layer.cornerRadius = s.bounds.size.height / 2;
    s.accessibilityLabel = title;
    r.control = s;
    __weak IPDHostPicker *w = self;
    r.refresh = ^(IPDMenuRow *row) { UISwitch *v = (UISwitch *)row.control; if (v.on != on()) [v setOn:on() animated:YES]; };
    s.on = on();
    objc_setAssociatedObject(s, @selector(toggled:), ^{ action(); [w refresh]; }, OBJC_ASSOCIATION_COPY_NONATOMIC);
    [s addTarget:self action:@selector(toggled:) forControlEvents:UIControlEventValueChanged];
    return r;
}

- (void)toggled:(UISwitch *)s {
    void (^action)(void) = objc_getAssociatedObject(s, @selector(toggled:));
    if (action) action(); // the switch then shows what came of it (a lock set on the computer stays)
}

- (void)choices:(NSArray<NSString *> *)names chosen:(NSInteger (^)(void))chosen pick:(void (^)(NSInteger i))pick {
    __weak IPDHostPicker *w = self;
    [names enumerateObjectsUsingBlock:^(NSString *name, NSUInteger i, BOOL *stop) {
        [self row:name value:^{ return chosen() == (NSInteger)i ? @"✓" : @""; } action:^{ pick((NSInteger)i); [w refresh]; }];
    }];
}

- (void)section:(NSString *)title {
    if (_y > 0) [self closeGroup];
    UILabel *l = [self label:14 weight:UIFontWeightRegular color:ipdRGB(0xbcbcbc) in:_body];
    l.text = title.localizedUppercaseString;
    l.frame = CGRectMake(21, _y + 17, kWidth - 42, 17);
    l.accessibilityTraits = UIAccessibilityTraitHeader;
    _y += 41;
}

- (void)closeGroup {
    UIView *line = [[UIView alloc] initWithFrame:CGRectMake(0, _y, kWidth, 1 / UIScreen.mainScreen.scale)];
    line.backgroundColor = [UIColor colorWithWhite:1 alpha:0.12];
    [_body addSubview:line];
}

- (UILabel *)note:(NSString *)text {
    [self closeGroup];
    UILabel *l = [self label:16 weight:UIFontWeightRegular color:ipdRGB(0xbcbcbc) in:_body];
    l.numberOfLines = 0;
    l.text = text;
    CGSize s = [l sizeThatFits:CGSizeMake(kWidth - 42, 1000)];
    l.frame = CGRectMake(21, _y + 10, kWidth - 42, ceil(s.height));
    _y += ceil(s.height) + 13;
    return l;
}

// A note whose words changed: its height follows.
- (void)fit:(UILabel *)l {
    CGRect f = l.frame;
    f.size.height = ceil([l sizeThatFits:CGSizeMake(f.size.width, 1000)].height);
    l.frame = f;
}

#pragma mark - words

static NSString *tenths(double v) { return [NSString localizedStringWithFormat:@"%.1f", v]; }

// the scale reads as speed: full sharpness on the left, balance on top, low latency on the right
static int needle(IPDStreamMode m) { return m == IPDStreamLowLatency ? 2 : m == IPDStreamBalanced ? 1 : 0; }

- (NSString *)modeName:(IPDStreamMode)m {
    return m == IPDStreamLowLatency ? T(@"Min. latency") : m == IPDStreamBalanced ? T(@"Balance") : T(@"Sharpness");
}

- (NSString *)streamSize { return _haveNow && _now.w ? [NSString stringWithFormat:@"%d × %d", _now.w, _now.h] : nil; }

- (NSString *)timerName:(int)minutes {
    if (minutes <= 0) return T(@"Off");
    return [NSString stringWithFormat:T(@"%d min"), minutes];
}

- (NSArray<NSString *> *)sideNames { return @[T(@"Nearest edge"), T(@"Top"), T(@"Right"), T(@"Bottom"), T(@"Left")]; }

- (UIImage *)rateIcon {
    int steps[3], n = 0;
    for (NSNumber *x in _rateSteps) if (n < 3) steps[n++] = x.intValue;
    if (!n) return nil;
    const int *s = steps, rate = _rate, bars = _rateBars;
    return ipdIcon(44, ^(CGContextRef c) { ipd_icon_rate(c, 44, UIColor.whiteColor.CGColor, rate, s, n, bars); });
}

static NSString *address(NSNetService *s) {
    for (NSData *d in s.addresses) {
        const struct sockaddr_in *a = d.bytes;
        char text[INET_ADDRSTRLEN];
        if (d.length >= sizeof *a && a->sin_family == AF_INET && inet_ntop(AF_INET, &a->sin_addr, text, sizeof text)) return @(text);
    }
    return nil;
}

// The listing of the computer the session runs with, while the menu browses.
- (NSNetService *)connectedService {
    for (NSNetService *s in _services) if ([s.name isEqualToString:self.connectedName]) return s;
    return nil;
}

// The session's address and port: what the client reports, else the Bonjour listing. A port of 0: not known.
- (NSString *)sessionIP:(long *)port {
    NSNetService *s = [self connectedService];
    *port = self.hostPort ? self.hostPort : s.port > 0 ? (long)s.port : 0;
    return self.hostAddress ? self.hostAddress : s ? address(s) : nil;
}

- (NSString *)linkLine {
    if (self.usb) return T(@"USB · Cable");
    long port;
    NSString *ip = [self sessionIP:&port];
    if (!ip) return @"Wi-Fi";
    return port ? [NSString stringWithFormat:@"Wi-Fi · %@:%ld", ip, port] : [NSString stringWithFormat:@"Wi-Fi · %@", ip];
}

- (NSString *)transport { return _haveNow ? [NSString stringWithFormat:@"%s · %s", _now.link, _now.transport] : self.usb ? @"USB" : @"Wi-Fi"; }

+ (NSString *)overlayLine:(NSString *)stats items:(IPDOverlayItems)items {
    IPDStatsLine s;
    if (!ipd_stats_parse(stats.UTF8String, &s)) return stats;
    NSMutableArray<NSString *> *a = [NSMutableArray array];
    if (items & IPDOverlayLink) [a addObject:[NSString stringWithFormat:@"%s · %s", s.link, s.transport]];
    if (items & IPDOverlaySize && s.w) [a addObject:[NSString stringWithFormat:@"%d×%d", s.w, s.h]];
    if (items & IPDOverlayFps) [a addObject:[NSString stringWithFormat:@"%d fps", s.fps]];
    if (items & IPDOverlayBitrate) [a addObject:[NSString stringWithFormat:T(@"%@ / %d Mbit/s"), tenths(s.mbps), (int)s.target]];
    const BOOL p95 = (items & IPDOverlayP95) != 0;
    if (items & IPDOverlayLatency) [a addObject:p95 ? [NSString stringWithFormat:T(@"latency %@ ms (p95 %@)"), tenths(s.latency), tenths(s.p95)]
                                                   : [NSString stringWithFormat:T(@"latency %@ ms"), tenths(s.latency)]];
    else if (p95) [a addObject:[NSString stringWithFormat:T(@"p95 %@ ms"), tenths(s.p95)]];
    if (items & IPDOverlayEncode) [a addObject:[NSString stringWithFormat:T(@"capture+encode %@ ms"), tenths(s.encode)]];
    if (items & IPDOverlayRtt) [a addObject:[NSString stringWithFormat:T(@"rtt %@ ms"), tenths(s.rtt)]];
    if (items & IPDOverlayDropped) [a addObject:[NSString stringWithFormat:T(@"dropped %d"), s.dropped]];
    return [a componentsJoinedByString:@" · "];
}

#pragma mark - the tabs

- (IPDMenuCard *)card:(NSString *)title x:(CGFloat)x width:(CGFloat)width in:(UIView *)pair action:(void (^)(void))action {
    IPDMenuCard *c = [[IPDMenuCard alloc] initWithFrame:CGRectMake(x, 0, width, 104)];
    c.title.text = title;
    c.action = action;
    [pair addSubview:c];
    return c;
}

- (void)buildBroadcast {
    __weak IPDHostPicker *w = self;
    UIView *pair = [[UIView alloc] initWithFrame:CGRectMake(20, 6, kWidth - 40, 104)];
    pair.backgroundColor = ipdRGB(0x324155);
    pair.layer.cornerRadius = 52;
    pair.clipsToBounds = YES;
    [_body addSubview:pair];
    const CGFloat full = kWidth - 40, half = _rate ? full / 2 : full;
    _modeCard = [self card:T(@"Mode") x:0 width:half in:pair action:^{ [w nextMode]; }];
    [_dial turnTo:needle(self.streamMode) animated:NO];
    if (_rate) {
        _rateCard = [self card:T(@"Stream") x:half width:half in:pair action:^{ IPDHostPicker *s = w; if (s.onRate) s.onRate(); }];
        UIView *line = [[UIView alloc] initWithFrame:CGRectMake(half, 26, 1, 52)];
        line.backgroundColor = [UIColor colorWithWhite:1 alpha:0.16];
        [pair addSubview:line];
    }
    _y = 120;
    CGFloat top = _y;
    if (self.audioMode >= 0)
        [self setting:T(@"Sound output") icon:^(CGContextRef c, CGColorRef color) { ipd_icon_sound(c, 26, color); }
                value:^{ return w.audioMode == 1 ? @"iPad" : T(@"Computer"); } action:^{ IPDHostPicker *s = w; if (s.onAudioMode) s.onAudioMode(); } top:top];
    if (self.displayMode >= 0)
        [self setting:T(@"Screen") icon:^(CGContextRef c, CGColorRef color) { ipd_icon_display(c, 26, color); }
                value:^{ return w.displayMode == 1 ? T(@"Mirroring") : T(@"Extension"); }
               action:^{ IPDHostPicker *s = w; if (s.onDisplayMode) s.onDisplayMode(s.displayMode == 1 ? 0 : 1); } top:top]; // the host answers; the row follows
    [self setting:T(@"Timer") icon:^(CGContextRef c, CGColorRef color) { ipd_icon_clock(c, 26, color); }
            value:^{ IPDHostPicker *s = w; return [s timerName:s.sleepMinutes]; } action:^{ [w go:IPDMenuTimer]; } top:top].more = YES;
}

- (IPDMenuRow *)setting:(NSString *)title icon:(void (^)(CGContextRef c, CGColorRef color))icon value:(NSString *(^)(void))value action:(void (^)(void))action top:(CGFloat)top {
    IPDMenuRow *r = [self row:title value:value action:action];
    r.frame = CGRectMake(20, r.frame.origin.y, kWidth - 40, 55);
    r.inset = 10;
    r.line = r.frame.origin.y > top;
    r.icon = ipdIcon(26, ^(CGContextRef c) { icon(c, UIColor.whiteColor.CGColor); });
    _y = CGRectGetMaxY(r.frame);
    return r;
}

- (void)nextMode {
    // the needle steps right: sharpness → balance → low latency, then back to sharpness
    IPDStreamMode m = self.streamMode;
    self.streamMode = m == IPDStreamQuality ? IPDStreamBalanced : m == IPDStreamBalanced ? IPDStreamLowLatency : IPDStreamQuality;
    if (self.onStreamMode) self.onStreamMode(self.streamMode);
}

- (void)buildControl {
    __weak IPDHostPicker *w = self;
    [self toggle:T(@"Trackpad") on:^{ return w.trackpad; } action:^{ IPDHostPicker *s = w; if (s.onTrackpad) s.onTrackpad(!s.trackpad); }];
    [self toggle:T(@"View only") on:^{ return w.locked; } action:^{ IPDHostPicker *s = w; if (s.onLock) s.onLock(); }];
    IPDMenuRow *speed = [self row:T(@"Pointer speed") value:nil action:nil];
    IPDMenuSlider *slider = [[IPDMenuSlider alloc] initWithFrame:CGRectMake(0, 0, 205, 44)];
    slider.value = self.pointerSpeed;
    slider.accessibilityLabel = T(@"Pointer speed");
    [slider addTarget:self action:@selector(pointerSpeedChanged:) forControlEvents:UIControlEventValueChanged];
    speed.control = slider;
    [self link:IPDMenuPosition value:^{ IPDHostPicker *s = w; return [s sideNames][(NSUInteger)(s.panelSide + 1)]; }];
    [self link:IPDMenuGestures value:nil];
}

- (void)pointerSpeedChanged:(UISlider *)slider {
    _pointerSpeed = slider.value;
    if (self.onPointerSpeed) self.onPointerSpeed(_pointerSpeed);
}

- (void)buildDetails {
    __weak IPDHostPicker *w = self;
    [self link:IPDMenuIndicators value:^{ return w.statsShown ? T(@"On") : T(@"Off"); }];
    [self link:IPDMenuDiagnostics value:nil];
    [self link:IPDMenuLog value:nil];
    [self link:IPDMenuAbout value:nil];
    [self link:IPDMenuLicenses value:nil];
}

#pragma mark - the pages under them

- (void)buildPage {
    switch (_page) {
        case IPDMenuComputers: [self buildComputers]; break;
        case IPDMenuManual: [self buildManual]; break;
        case IPDMenuTrusted: [self buildTrusted]; break;
        case IPDMenuQuality: [self buildQuality]; break;
        case IPDMenuTimer: [self buildTimer]; break;
        case IPDMenuPosition: [self buildPosition]; break;
        case IPDMenuGestures: [self buildGestures]; break;
        case IPDMenuIndicators: [self buildIndicators]; break;
        case IPDMenuDiagnostics: [self buildDiagnostics]; break;
        case IPDMenuLog:
            [self section:T(@"Latest events first")];
            for (NSArray<NSString *> *e in _events) [self info:e[1] value:^{ return e[0]; }];
            if (!_events.count) [self info:T(@"Nothing yet") value:nil];
            break;
        case IPDMenuAbout: [self buildAbout]; break;
        case IPDMenuLicenses:
            [self section:T(@"Components")];
            [self info:@"ShowMyScreen" value:^{ return @"GPL 3.0"; }];
            [self info:@"Opus" value:^{ return @"BSD 3-Clause"; }];
            [self info:@"Monocypher" value:^{ return @"BSD 2-Clause / CC0"; }];
            break;
        default: break;
    }
}

// The connection, the computers, what to do: only the computers scroll, so "Disconnect" and the rest are always in sight.
- (void)buildComputers {
    __weak IPDHostPicker *w = self;
    [self section:self.connected ? T(@"Now connected") : T(@"Choose a computer")];
    if (self.connected) {
        IPDMenuRow *r = [self info:self.connectedName ?: @"" value:^{ return [w transport]; }];
        long port = 0;
        NSString *ip = self.usb ? nil : [self sessionIP:&port];
        [self row:r under:self.usb ? [T(@"Cable") stringByAppendingString:@" · usbmuxd"] : !ip ? nil : port ? [NSString stringWithFormat:@"%@:%ld", ip, port] : ip];
    } else {
        [self info:T(@"No broadcast") value:nil];
    }
    if (_message.length) {
        UILabel *l = [self note:_message];
        if (_failed) { l.textColor = ipdRGB(0xff6b62); l.font = [UIFont systemFontOfSize:16 weight:UIFontWeightMedium]; [self fit:l]; }
    }
    [self section:T(@"Available computers")];
    const CGFloat top = _y;
    _list = [IPDMenuBody new];
    _list.indicatorStyle = UIScrollViewIndicatorStyleWhite;
    _list.delegate = self;
    [_body addSubview:_list];
    _into = _list;
    _y = 0;
    NSMutableArray<NSNetService *> *all = [NSMutableArray array]; // the paired ones first
    for (int paired = 1; paired >= 0; paired--)
        for (NSNetService *s in _services)
            if ([self isPaired:s] == paired && !(self.connected && [s.name isEqualToString:self.connectedName])) [all addObject:s];
    for (NSNetService *s in all) {
        NSString *ip = address(s);
        NSString *state = s.TXTRecordData ? ([self isPaired:s] ? T(@"Paired") : T(@"New")) : @"";
        IPDMenuRow *r = [self row:s.name value:^{ return state; } action:^{ [w tapped:s]; }];
        [self row:r under:ip ? [NSString stringWithFormat:@"%@ · Wi-Fi", ip] : @"Wi-Fi"];
    }
    if (!all.count) [self info:T(@"Searching for computers…") value:nil].title.textColor = ipdRGB(0xbcbcbc);
    const CGFloat full = _y, below = 45 * (self.connected ? 4 : 3) + 6;
    const CGFloat shown = MIN(full, MAX(93, [self mostBody] - top - below)); // at least a row and a half
    _into = _body;
    _list.frame = CGRectMake(0, top, kWidth, shown);
    _list.contentSize = CGSizeMake(kWidth, full);
    _y = top + shown;
    _more = [[IPDMenuFade alloc] initWithFrame:CGRectMake(0, _y - 34, kWidth, 34)];
    [_body addSubview:_more];

    UIView *foot = [[UIView alloc] initWithFrame:CGRectMake(0, _y, kWidth, below + 24)]; // on under the round corners
    foot.backgroundColor = ipdRGB(0x1a212c);
    [_body addSubview:foot];
    [self row:T(@"Connect by address") value:nil action:^{ [w go:IPDMenuManual]; }].more = YES;
    [self toggle:T(@"Connect automatically") on:^{ return w.autoReturn; } action:^{
        IPDHostPicker *s = w;
        s.autoReturn = !s.autoReturn;
        if (s.onAutoReturn) s.onAutoReturn(s.autoReturn);
    }];
    [self link:IPDMenuTrusted value:nil];
    if (self.connected)
        [self row:T(@"Disconnect") value:nil action:^{ IPDHostPicker *s = w; if (s.onDisconnect) s.onDisconnect(); }].title.textColor = ipdRGB(0xff6b62);
    _y += 6 - kFoot;
}

// A second, smaller line under a row's title; the row grows to hold it.
- (void)row:(IPDMenuRow *)r under:(NSString *)text {
    if (!text.length) return;
    r.sub.text = text;
    CGRect f = r.frame;
    _y += 62 - f.size.height;
    f.size.height = 62;
    r.frame = f;
}

- (CGFloat)mostBody { return self.superview ? MIN(kMostBody, self.superview.bounds.size.height - kNav - 40) : kMostBody; }

// The fade at the computers' lower edge: there is more below.
- (void)scrollViewDidScroll:(UIScrollView *)v {
    if (v == _list) _more.hidden = v.contentSize.height - v.bounds.size.height - v.contentOffset.y < 4;
}

- (void)tapped:(NSNetService *)s {
    if (_tapped) return;
    _tapped = YES;
    const unsigned tap = ++_taps;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 150 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
        if (tap != self->_taps) return;
        self->_tapped = NO;
        [self pick:s];
    });
}

- (void)dropPick {
    _taps++;
    _tapped = NO;
    _pending = nil;
    _byAddress = _dialedAddress = NO;
    self.message = nil;
    [self checkChoosing];
}

- (void)pick:(NSNetService *)s {
    _pending = nil; // an earlier pick still being resolved is off
    _byAddress = _dialedAddress = NO;
    self.message = [NSString stringWithFormat:T(@"Connecting to %@…"), s.name];
    if (s.hostName && s.port > 0) {
        if (self.onConnect) self.onConnect(s.hostName, (uint16_t)s.port, s.name, YES);
    } else {
        _pending = s;
        [self checkChoosing];
        s.delegate = self;
        [s resolveWithTimeout:5];
    }
}

- (void)field:(UITextField *)f title:(NSString *)title text:(NSString *)text hint:(NSString *)hint {
    IPDMenuRow *r = [self row:title value:nil action:nil];
    f.textColor = UIColor.whiteColor;
    f.tintColor = ipdRGB(IPD_BLUE);
    f.text = text;
    if (hint) f.attributedPlaceholder = [[NSAttributedString alloc] initWithString:hint attributes:@{NSForegroundColorAttributeName: ipdRGB(0x647285)}]; // dim: an example, not a value
    f.keyboardType = UIKeyboardTypeNumbersAndPunctuation;
    f.keyboardAppearance = UIKeyboardAppearanceDark;
    f.autocorrectionType = UITextAutocorrectionTypeNo;
    f.returnKeyType = UIReturnKeyGo;
    f.accessibilityLabel = title;
    f.delegate = self;
    r.control = f;
    [r addTarget:f action:@selector(becomeFirstResponder) forControlEvents:UIControlEventTouchUpInside]; // the whole row
}

- (void)buildTrusted {
    __weak IPDHostPicker *w = self;
    [self section:T(@"Paired over Wi-Fi")];
    NSDictionary<NSString *, NSString *> *all = [IPDSecure.shared trustedHosts];
    NSArray<NSString *> *keys = [all keysSortedByValueUsingSelector:@selector(localizedCaseInsensitiveCompare:)];
    for (NSString *key in keys) {
        NSString *name = all[key].length ? all[key] : [key substringToIndex:8];
        [self row:name value:^{ return T(@"Forget"); } action:^{ IPDHostPicker *s = w; if (s.onForget) s.onForget(key, name); }]
            .value.textColor = ipdRGB(0xff6b62);
    }
    if (!keys.count) [self info:T(@"No computers") value:nil];
    [self note:T(@"After Forget, connecting over Wi-Fi will need pairing again. The cable needs no pairing.")];
}

- (void)buildQuality {
    __weak IPDHostPicker *w = self;
    [self section:T(@"Mode")];
    [self choices:@[T(@"Full sharpness"), T(@"Balance"), T(@"Low latency")] chosen:^{ return (NSInteger)w.streamMode; } pick:^(NSInteger i) {
        IPDHostPicker *s = w;
        if ((NSInteger)s.streamMode == i) return;
        s.streamMode = (IPDStreamMode)i;
        if (s.onStreamMode) s.onStreamMode(s.streamMode);
    }];
    [self info:T(@"Stream size") value:^{ return [w streamSize] ?: @"—"; }];
}

- (void)buildTimer {
    __weak IPDHostPicker *w = self;
    NSMutableArray *names = [NSMutableArray array];
    for (int i = 0; i < IPD_SLEEP_CHOICES; i++) [names addObject:[self timerName:ipd_sleep_choices[i]]];
    [self section:T(@"Disconnect after")];
    [self choices:names chosen:^{
        for (int i = 0; i < IPD_SLEEP_CHOICES; i++) if (ipd_sleep_choices[i] == w.sleepMinutes) return (NSInteger)i;
        return (NSInteger)-1;
    } pick:^(NSInteger i) {
        IPDHostPicker *s = w;
        s.sleepMinutes = ipd_sleep_choices[i];
        if (s.onSleepTimer) s.onSleepTimer(s.sleepMinutes);
    }];
    [self note:[NSString stringWithFormat:T(@"In the last %d seconds the iPad asks whether to go on with the session."), IPD_SLEEP_WARN_S]];
}

- (void)buildPosition {
    __weak IPDHostPicker *w = self;
    [self section:T(@"Show the panel")];
    [self choices:[self sideNames] chosen:^{ return (NSInteger)w.panelSide + 1; } pick:^(NSInteger i) {
        IPDHostPicker *s = w;
        s.panelSide = (int)i - 1;
        if (s.onPanelSide) s.onPanelSide(s.panelSide);
    }];
    [self note:T(@"The nearest edge is the one closest to the middle of the three touches. The panel appears at the middle of the side.")];
}

- (void)buildManual {
    __weak IPDHostPicker *w = self;
    [self section:T(@"Network address")];
    UIFont *font = [UIFont monospacedDigitSystemFontOfSize:19 weight:UIFontWeightRegular];
    _ip = [[IPDMaskField alloc] initWithFrame:CGRectMake(0, 0, 270, 44) mask:IPDMaskAddress font:font];
    [self field:_ip title:@"IPv4" text:_ipDraft hint:nil];
    _port = [[UITextField alloc] initWithFrame:CGRectMake(0, 0, 270, 44)];
    _port.font = font;
    _port.textAlignment = NSTextAlignmentRight;
    [self field:_port title:T(@"Port") text:_portDraft hint:[NSString stringWithFormat:@"%d", kHostPort]]; // left empty: this one
    [self row:T(@"Connect") value:nil action:^{ [w connectByAddress]; }].title.textColor = ipdRGB(IPD_BLUE);
    _hint = [self note:T(@"The computer's address, not the router's: it is in the computer's network settings. The port is the host's own unless you changed it.")];
    _y = MAX(_y, CGRectGetMinY(_hint.frame) + 63); // three lines: an error may be longer than this
    if (_byAddress && _message.length) [self hint:_message bad:_failed];
}

// Said under the address: the page stays, so the address can be corrected at once.
- (void)hint:(NSString *)text bad:(BOOL)bad {
    _hint.text = text;
    _hint.textColor = ipdRGB(bad ? 0xff6b62 : 0xbcbcbc);
    _hint.font = [UIFont systemFontOfSize:16 weight:bad ? UIFontWeightMedium : UIFontWeightRegular];
    [self fit:_hint];
}

- (BOOL)textFieldShouldReturn:(UITextField *)f {
    [self connectByAddress];
    return NO;
}

- (void)connectByAddress {
    char text[16];
    uint16_t port;
    bool badPort;
    NSString *portText = _port.text.length ? _port.text : _port.placeholder;
    if (!ipd_address_parse(_ip.text.UTF8String, portText.UTF8String, text, &port, &badPort)) {
        UITextField *bad = badPort ? _port : _ip;
        bad.textColor = ipdRGB(0xff6b62);
        [bad becomeFirstResponder];
        NSString *problem = badPort ? T(@"Incorrect port.") : T(@"Incorrect address. Example: 192.168.1.10");
        [self hint:problem bad:YES];
        UIAccessibilityPostNotification(UIAccessibilityAnnouncementNotification, problem);
        return;
    }
    NSString *ip = @(text);
    [self endEditing:YES];
    _pending = nil;
    _byAddress = _dialedAddress = YES;
    self.message = [NSString stringWithFormat:T(@"Connecting to %@…"), ip];
    if (self.onConnect) self.onConnect(ip, port, ip, YES);
}

- (BOOL)textField:(UITextField *)f shouldChangeCharactersInRange:(NSRange)r replacementString:(NSString *)s {
    f.textColor = UIColor.whiteColor;
    _typedAt = NSDate.timeIntervalSinceReferenceDate;
    [self checkChoosing];
    // the port: at most five digits and no more than 65535; a deletion always goes through
    if (f != _ip) return !s.length || ipd_port_draft([f.text ?: @"" stringByReplacingCharactersInRange:r withString:s].UTF8String);
    [_ip change:r to:s];
    return NO;
}

- (void)buildGestures {
    __weak IPDHostPicker *w = self;
    NSString *(^(^is)(NSString *))(void) = ^(NSString *t) { return ^{ return t; }; };
    [self section:T(@"Control")];
    [self info:T(@"Pointer") value:^{ return w.trackpad ? T(@"Trackpad") : T(@"Direct touch"); }];
    [self info:T(@"View only") value:^{ return w.locked ? T(@"On") : T(@"Off"); }];
    [self section:T(@"One finger")];
    [self info:T(@"Tap") value:is(T(@"Left click"))];
    [self info:T(@"Double tap") value:is(T(@"Double click"))];
    [self info:T(@"Hold") value:is(T(@"Press the button and hold"))];
    [self info:T(@"Move") value:^{ return w.trackpad ? T(@"Moves the pointer") : T(@"Drag"); }];
    if (self.trackpad) [self info:T(@"Tap, then move") value:is(T(@"Drag"))];
    [self section:T(@"Two fingers")];
    [self info:T(@"Tap") value:is(T(@"Right click"))];
    [self info:T(@"Move") value:is(T(@"Scroll"))];
    [self info:T(@"Pinch") value:is(T(@"Zoom of the picture"))];
    [self section:T(@"Three fingers")];
    [self info:T(@"Tap") value:is(T(@"Switches the sound"))];
    [self info:T(@"Hold for 0.8 s") value:is(T(@"Control panel"))];
    [self info:T(@"Swipe") value:is(T(@"Desktops"))];
}

- (void)buildIndicators {
    __weak IPDHostPicker *w = self;
    void (^item)(NSString *, IPDOverlayItems) = ^(NSString *title, IPDOverlayItems bit) {
        [self toggle:title on:^{ return (BOOL)((w.overlayItems & bit) != 0); } action:^{
            IPDHostPicker *s = w;
            s.overlayItems ^= bit;
            if (s.onOverlayItems) s.onOverlayItems(s.overlayItems);
        }];
    };
    [self section:T(@"Over the picture")];
    [self toggle:T(@"Show indicators") on:^{ return w.statsShown; } action:^{
        IPDHostPicker *s = w;
        s.statsShown = !s.statsShown;
        if (s.onStats) s.onStats(s.statsShown);
    }];
    [self section:T(@"Broadcast")];
    item(T(@"Frame rate"), IPDOverlayFps);
    item(T(@"Latency"), IPDOverlayLatency);
    item(T(@"Latency p95"), IPDOverlayP95);
    item(T(@"Capture and encoding"), IPDOverlayEncode);
    item(@"RTT", IPDOverlayRtt);
    item(T(@"Dropped frames"), IPDOverlayDropped);
    item(T(@"Resolution"), IPDOverlaySize);
    item(T(@"Bitrate"), IPDOverlayBitrate);
    item(T(@"Connection type"), IPDOverlayLink);
    [self section:T(@"Device")];
    item(T(@"Battery"), IPDOverlayBattery);
    item(T(@"Timer"), IPDOverlayTimer);
    [self section:T(@"Preview")];
    UIView *box = [[UIView alloc] initWithFrame:CGRectMake(0, _y, kWidth, 52)];
    box.backgroundColor = ipdRGB(0x33465b);
    [_body addSubview:box];
    _preview = [self label:12 weight:UIFontWeightRegular color:UIColor.whiteColor in:box];
    _preview.numberOfLines = 0; // everything on takes two lines here, one over the picture
    _preview.frame = CGRectMake(15, 0, kWidth - 30, 52);
    _y += 52;
    [self note:T(@"The countdown shows while the timer is on.")];
}

- (void)buildDiagnostics {
    __weak IPDHostPicker *w = self;
    // a value of the statistics line, a dash until there is one
    NSString *(^(^now)(NSString *(^)(IPDStatsLine)))(void) = ^(NSString *(^text)(IPDStatsLine)) {
        return ^NSString *{ IPDHostPicker *s = w; return s && s->_haveNow ? text(s->_now) : @"—"; };
    };
    [self section:T(@"Connection")];
    [self info:T(@"Transport") value:^{ return [w transport]; }];
    [self info:@"RTT" value:now(^(IPDStatsLine s) { return [NSString stringWithFormat:T(@"%@ ms"), tenths(s.rtt)]; })];
    [self section:T(@"Video")];
    [self info:T(@"Codec") value:^{ return @"H.264"; }];
    [self info:T(@"Resolution") value:^{ return [w streamSize] ?: @"—"; }];
    [self info:T(@"Frame rate") value:now(^(IPDStatsLine s) { return [NSString stringWithFormat:@"%d fps", s.fps]; })];
    [self info:T(@"Bitrate") value:now(^(IPDStatsLine s) { return [NSString stringWithFormat:T(@"%@ / %d Mbit/s"), tenths(s.mbps), (int)s.target]; })];
    [self section:T(@"Performance")];
    [self info:T(@"Latency") value:now(^(IPDStatsLine s) { return [NSString stringWithFormat:T(@"%@ ms"), tenths(s.latency)]; })];
    [self info:T(@"Latency p95") value:now(^(IPDStatsLine s) { return [NSString stringWithFormat:T(@"%@ ms"), tenths(s.p95)]; })];
    [self info:T(@"Capture and encoding") value:now(^(IPDStatsLine s) { return [NSString stringWithFormat:T(@"%@ ms"), tenths(s.encode)]; })];
    [self info:T(@"Dropped frames") value:now(^(IPDStatsLine s) { return [NSString stringWithFormat:@"%d", s.dropped]; })];
    [self link:IPDMenuLog value:nil];
}

// When the app's signature ends: only an app signed with a developer's profile carries one, an app installed
// through the jailbreak does not expire.
static NSString *signedUntil(void) {
    NSString *path = [NSBundle.mainBundle pathForResource:@"embedded" ofType:@"mobileprovision"];
    NSData *d = path ? [NSData dataWithContentsOfFile:path] : nil;
    if (!d) return nil;
    NSRange a = [d rangeOfData:[@"<?xml" dataUsingEncoding:NSUTF8StringEncoding] options:0 range:NSMakeRange(0, d.length)];
    NSRange b = [d rangeOfData:[@"</plist>" dataUsingEncoding:NSUTF8StringEncoding] options:0 range:NSMakeRange(0, d.length)];
    if (a.location == NSNotFound || b.location == NSNotFound || b.location < a.location) return nil;
    NSDictionary *p = [NSPropertyListSerialization propertyListWithData:[d subdataWithRange:NSMakeRange(a.location, NSMaxRange(b) - a.location)] options:0 format:NULL error:NULL];
    NSDate *end = [p isKindOfClass:NSDictionary.class] ? p[@"ExpirationDate"] : nil;
    return [end isKindOfClass:NSDate.class] ? [NSDateFormatter localizedStringFromDate:end dateStyle:NSDateFormatterShortStyle timeStyle:NSDateFormatterNoStyle] : nil;
}

- (void)buildAbout {
    char machine[32] = "";
    size_t len = sizeof machine;
    if (sysctlbyname("hw.machine", machine, &len, NULL, 0) != 0) machine[0] = 0;
    machine[sizeof machine - 1] = 0;
    NSString *model = @(machine), *until = signedUntil();
    [self section:@"ShowMyScreen"];
    [self info:T(@"App version") value:^{ 
        NSString *v = [NSBundle.mainBundle objectForInfoDictionaryKey:@"CFBundleShortVersionString"] ?: @"—";
#ifdef IPD_DEV
        v = [v stringByAppendingString:@" · test"];
#endif
        return v;
    }];
    [self info:T(@"Protocol version") value:^{ return [NSString stringWithFormat:@"%d", IPD_PROTOCOL_VERSION]; }];
    [self info:T(@"Signed until") value:^{ return until ?: T(@"No expiry"); }];
    [self section:T(@"Device")];
    [self info:T(@"Model") value:^{ return [model hasPrefix:@"iPad3,"] && [model substringFromIndex:6].intValue >= 4 ? [@"iPad 4 · " stringByAppendingString:model] : model; }];
    [self info:T(@"iOS version") value:^{ return UIDevice.currentDevice.systemVersion; }];
    [self section:T(@"Project")];
    [self link:IPDMenuLicenses value:nil];
    [self row:@"GitHub ↗" value:nil action:^{
        [UIApplication.sharedApplication openURL:[NSURL URLWithString:@"https://github.com/Jlucblu/ShowMyScreen"]];
    }].title.textColor = ipdRGB(IPD_BLUE);
}

#pragma mark - state

- (void)addEvent:(NSString *)text {
    if (!text.length) return;
    NSString *time = [NSDateFormatter localizedStringFromDate:[NSDate date] dateStyle:NSDateFormatterNoStyle timeStyle:NSDateFormatterMediumStyle];
    [_events insertObject:@[time, text] atIndex:0];
    if (_events.count > 100) [_events removeLastObject];
    if (_page == IPDMenuLog) [self rebuild];
}

- (void)setMessage:(NSString *)message { [self say:message failed:NO]; }
- (void)fail:(NSString *)reason {
    _byAddress = _dialedAddress; // the menu may have been closed or the page left and opened again meanwhile
    _dialedAddress = NO;
    [self say:reason failed:YES];
}

- (void)say:(NSString *)message failed:(BOOL)failed {
    if (failed == _failed && (message == _message || [message isEqualToString:_message])) return;
    _message = [message copy];
    _failed = failed && message.length;
    if (self.hidden) return;
    if (_failed) UIAccessibilityPostNotification(UIAccessibilityAnnouncementNotification, message);
    if (_page == IPDMenuManual && _byAddress && _message.length) { [self hint:_message bad:_failed]; return; }
    [self dropAddressFailure]; // the page was left before the answer: the log has it
    if (_page == IPDMenuHome && _message.length) [self go:IPDMenuComputers];
    else if (_page == IPDMenuComputers) { _stale = YES; [self computersChanged]; }
}

// What went wrong with a typed address is said under it and nowhere else.
- (void)dropAddressFailure {
    if (!_byAddress || !_failed) return;
    _message = nil;
    _failed = _byAddress = NO;
}

- (void)setConnected:(BOOL)connected {
    if (connected == _connected) return;
    _connected = connected;
    if (connected) _byAddress = _dialedAddress = NO;
    [_trail removeAllObjects];
    if (!connected && _page == IPDMenuManual && !self.hidden) [_trail addObject:@(IPDMenuComputers)]; // an address is being typed: it stays
    else _page = connected ? IPDMenuHome : IPDMenuComputers;
    [self rebuild];
}

- (void)setConnectedName:(NSString *)name { _connectedName = [name copy]; [self computersChanged]; }
- (void)setUsb:(BOOL)usb { _usb = usb; [self computersChanged]; }

- (void)setStatsLine:(NSString *)line {
    _statsLine = [line copy];
    _haveNow = ipd_stats_parse(line.UTF8String, &_now);
    [self refresh];
}

- (void)setRate:(int)mbit steps:(NSArray<NSNumber *> *)steps autoBars:(int)autoBars {
    BOOL other = !_rate != !mbit; // the card comes or goes
    _rate = mbit;
    _rateSteps = steps;
    _rateBars = autoBars;
    if (other) [self rebuildHome]; else [self refresh];
}

// The broadcast tab's settings came or went; the other tabs (a slider may be moving there) do not show them.
- (void)rebuildHome { if (_page == IPDMenuHome && _tab == 0) [self rebuild]; }

- (void)setAudioMode:(int)mode {
    BOOL other = (_audioMode < 0) != (mode < 0);
    _audioMode = mode;
    if (other) [self rebuildHome]; else [self refresh];
}

- (void)setDisplayMode:(int)mode {
    BOOL other = (_displayMode < 0) != (mode < 0);
    _displayMode = mode;
    if (other) [self rebuildHome]; else [self refresh];
}

- (void)setStreamMode:(IPDStreamMode)mode { _streamMode = mode; [self refresh]; }
- (void)setSleepMinutes:(int)minutes { _sleepMinutes = minutes; [self refresh]; }
- (void)setPanelSide:(int)side { _panelSide = side < IPD_SIDE_NEAREST || side > IPD_SIDE_LEFT ? IPD_SIDE_NEAREST : side; [self refresh]; }
- (void)setTrackpad:(BOOL)on { _trackpad = on; [self refresh]; }
- (void)setLocked:(BOOL)locked { _locked = locked; [self refresh]; }
- (void)setStatsShown:(BOOL)shown { _statsShown = shown; [self refresh]; }

#pragma mark - Bonjour

// Bonjour browsing only while the panel is on screen: during a session nothing reads the list, and the
// search keeps the iPad's radio busy (backlog 9). Opening the panel lists the computers again in ~1 s.
- (void)setHidden:(BOOL)hidden {
    if (hidden == self.hidden) return;
    [super setHidden:hidden];
    if (hidden) {
        [self endEditing:YES];
        [_trail removeAllObjects];
        if (self.connected) { _message = nil; _failed = _byAddress = NO; _page = IPDMenuHome; }
        [self checkChoosing];
    } else {
        // something to say about a connection, or no session: the computers (about a typed address: its page)
        if (!self.connected || _message.length) _page = IPDMenuComputers;
        if (self.connected && _page == IPDMenuComputers) [_trail addObject:@(IPDMenuHome)];
        if (_byAddress && _failed) { [_trail addObject:@(IPDMenuComputers)]; _page = IPDMenuManual; }
        [self rebuild];
    }
    if (!self.foreground) return;
    if (hidden) [self stopBrowsing];
    else [self startBrowsing];
}

- (void)startBrowsing {
    [self stopBrowsing];
    _browser = [NSNetServiceBrowser new];
    _browser.delegate = self;
    [_browser searchForServicesOfType:@"_ipd-host._tcp." inDomain:@"local."];
}

- (void)stopBrowsing {
    [_browser stop];
    _browser = nil;
    for (NSNetService *s in _services) [s stop];
    [_services removeAllObjects];
    _pending = nil;
    [self computersChanged];
}

- (void)netServiceBrowser:(NSNetServiceBrowser *)b didFindService:(NSNetService *)s moreComing:(BOOL)more {
    // the same computer is reported once per network interface: list it once
    for (NSNetService *x in _services) if ([x.name isEqualToString:s.name]) { if (!more) [self computersChanged]; return; }
    [_services addObject:s];
    s.delegate = self;
    [s resolveWithTimeout:5]; // brings the TXT record (paired or not) and the address
    if (!more) [self computersChanged];
}

- (void)netServiceBrowser:(NSNetServiceBrowser *)b didRemoveService:(NSNetService *)s moreComing:(BOOL)more {
    [_services removeObject:s];
    if (!more) [self computersChanged];
}

- (void)netServiceDidResolveAddress:(NSNetService *)s {
    [self computersChanged];
    BOOL autoPick = !self.connected && !self.choosing && self.autoConnectName && [s.name isEqualToString:self.autoConnectName];
    if (s == _pending || autoPick) {
        BOOL byUser = s == _pending;
        if (byUser) _pending = nil;
        if (autoPick) self.autoConnectName = nil; // once
        if (self.onConnect) self.onConnect(s.hostName, (uint16_t)s.port, s.name, byUser);
        [self checkChoosing];
    }
}

- (void)netService:(NSNetService *)s didNotResolve:(NSDictionary *)err {
    if (s == _pending) {
        _pending = nil;
        [self checkChoosing];
        [self fail:[NSString stringWithFormat:T(@"Could not reach %@."), s.name]];
        [self addEvent:self.message];
    }
}

- (BOOL)isPaired:(NSNetService *)s {
    NSData *txt = s.TXTRecordData;
    if (!txt) return NO;
    NSData *idData = [NSNetService dictionaryFromTXTRecordData:txt][@"id"];
    NSString *idHex = idData ? [[NSString alloc] initWithData:idData encoding:NSUTF8StringEncoding] : nil;
    return idHex && [IPDSecure.shared isTrustedKeyPrefix:idHex];
}

- (BOOL)autoConnectIfVisible {
    if (!self.autoConnectName || self.connected) return NO;
    for (NSNetService *s in _services) {
        if (![s.name isEqualToString:self.autoConnectName]) continue;
        if (s.hostName && s.port > 0) {
            self.autoConnectName = nil;
            if (self.onConnect) self.onConnect(s.hostName, (uint16_t)s.port, s.name, NO);
            return YES;
        } else {
            // listed but never resolved (a resolve that failed is not retried by itself): try again; it
            // connects from netServiceDidResolveAddress
            s.delegate = self;
            [s resolveWithTimeout:5];
        }
        return NO;
    }
    return NO;
}

@end
