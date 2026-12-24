// The menu's pages rendered on the Mac (Mac Catalyst: the app's own UIKit code), to look at them before they
// reach the iPad: make menu-preview LANG_UI=ru → build/menu-*.png. The computers are made up.
#import "IPDAlert.h"
#import "IPDHostPicker.h"
#import "IPDMenuViews.h"
#import "IPDSecure.h"
#import <arpa/inet.h>

// a computer as Bonjour would list it
@interface FakeService : NSNetService
@property (nonatomic, copy) NSString *ip;
@property (nonatomic) BOOL known;
@end
@implementation FakeService
- (NSArray<NSData *> *)addresses {
    struct sockaddr_in a = {.sin_len = sizeof a, .sin_family = AF_INET};
    inet_pton(AF_INET, self.ip.UTF8String, &a.sin_addr);
    return @[[NSData dataWithBytes:&a length:sizeof a]];
}
- (NSInteger)port { return 47801; }
- (NSString *)hostName { return @"host.local."; }
- (NSData *)TXTRecordData { return [NSNetService dataFromTXTRecordDictionary:@{@"id": [(self.known ? @"0707070707070707" : @"ffffffffffffffff") dataUsingEncoding:NSUTF8StringEncoding]}]; }
- (void)resolveWithTimeout:(NSTimeInterval)t {}
@end

@interface IPDHostPicker (Preview) <NSNetServiceBrowserDelegate>
- (void)go:(IPDMenuPage)page;
- (void)selectTab:(NSInteger)i;
- (void)connectByAddress;
- (void)goBack;
- (void)pressIn:(UIButton *)b;
- (void)pressOut:(UIButton *)b;
@end

static UIView *screen;

static void shot(NSString *name) {
    [screen layoutIfNeeded];
    UIGraphicsBeginImageContextWithOptions(screen.bounds.size, YES, 2);
    [screen.layer renderInContext:UIGraphicsGetCurrentContext()];
    UIImage *img = UIGraphicsGetImageFromCurrentImageContext();
    UIGraphicsEndImageContext();
    NSString *dir = NSProcessInfo.processInfo.environment[@"OUT"] ?: @".";
    [UIImagePNGRepresentation(img) writeToFile:[dir stringByAppendingFormat:@"/menu-%@.png", name] atomically:YES];
}

static void draw(void) {
    screen = [[UIView alloc] initWithFrame:CGRectMake(0, 0, 1024, 768)];
    screen.backgroundColor = [UIColor colorWithRed:0.45 green:0.55 blue:0.66 alpha:1];
    UIWindow *win = [[UIWindow alloc] initWithFrame:screen.bounds];
    [win addSubview:screen];
    win.hidden = NO;
    uint8_t key[32];
    memset(key, 7, 32);
    [IPDSecure.shared trustKey:key name:@"MacBook Pro"];
    key[0] = 8;
    [IPDSecure.shared trustKey:key name:@"Ubuntu Desktop"];

    IPDHostPicker *m = [[IPDHostPicker alloc] initWithFrame:CGRectMake(0, 0, 560, 440)];
    m.center = CGPointMake(512, 384);
    [screen addSubview:m];
    m.message = NSLocalizedString(@"Waiting for host…", nil);
    shot(@"00-searching");
    NSArray *all = @[@[@"MacBook Pro", @"192.168.1.10", @YES], @[@"Ubuntu Desktop", @"192.168.1.12", @YES], @[@"Mac mini", @"192.168.1.23", @NO]];
    for (NSArray *c in all) {
        FakeService *s = [[FakeService alloc] initWithDomain:@"local." type:@"_ipd-host._tcp." name:c[0]];
        s.ip = c[1];
        s.known = [c[2] boolValue];
        [m netServiceBrowser:[NSNetServiceBrowser new] didFindService:s moreComing:NO];
    }
    m.message = nil;
    shot(@"01-not-connected");
    [m go:IPDMenuManual];
    shot(@"02-by-address");
    // a finger on the IPv4 field reaches it, and it takes what is typed
    UIView *hit = [m hitTest:CGPointMake(440, 55 + 41 + 22) withEvent:nil];
    if (![hit isKindOfClass:UITextField.class] || ![hit.accessibilityLabel isEqual:@"IPv4"]) { NSLog(@"IPv4: the touch goes to %@", hit); exit(1); }
    UITextField *ip = (UITextField *)hit;
    // typed digit by digit as the keyboard does it, the caret where it was left
    void (^type)(NSString *) = ^(NSString *s) {
        for (NSUInteger i = 0; i < s.length; i++) [ip.delegate textField:ip shouldChangeCharactersInRange:NSMakeRange(ip.text.length, 0) replacementString:[s substringWithRange:NSMakeRange(i, 1)]];
    };
    void (^expect)(NSString *) = ^(NSString *s) { if (![ip.text isEqual:s]) { NSLog(@"IPv4: %@, not %@", ip.text, s); exit(1); } };
    type(@"192168");
    expect(@"192.168.");
    shot(@"02-by-address-typing");
    [ip.delegate textField:ip shouldChangeCharactersInRange:NSMakeRange(7, 1) replacementString:@""]; // the dot goes, and comes back
    expect(@"192.168");
    type(@"1.23");
    expect(@"192.168.1.23");
    [ip.delegate textField:ip shouldChangeCharactersInRange:NSMakeRange(3, 1) replacementString:@""]; // 192168 is no part
    expect(@"192.168.1.23");
    [ip.delegate textField:ip shouldChangeCharactersInRange:NSMakeRange(8, 1) replacementString:@"7"];
    expect(@"192.168.7.23");
    [ip.delegate textField:ip shouldChangeCharactersInRange:NSMakeRange(0, 12) replacementString:@"256.1.1.1"]; // pasted: not bent into 25.6.1.1
    expect(@"256.1.1.1");
    // what is wrong is told: the address, or the port
    void (^wrong)(NSString *, NSString *) = ^(NSString *text, NSString *name) {
        [m connectByAddress];
        if (![((UILabel *)[m valueForKey:@"hint"]).text isEqual:text]) { NSLog(@"by address: says %@", ((UILabel *)[m valueForKey:@"hint"]).text); exit(1); }
        shot(name);
    };
    wrong(NSLocalizedString(@"Incorrect address. Example: 192.168.1.10", nil), @"02-by-address-wrong");
    [ip.delegate textField:ip shouldChangeCharactersInRange:NSMakeRange(0, 9) replacementString:@" 192.168.1.23 "];
    expect(@"192.168.1.23");
    UITextField *portField = [m valueForKey:@"port"];
    for (NSString *d in @[@"0", @"6", @"5", @"5", @"3", @"6", @"5", @"1"]) // no 0 first, no 65536, no sixth digit
        if ([portField.delegate textField:portField shouldChangeCharactersInRange:NSMakeRange(portField.text.length, 0) replacementString:d]) portField.text = [portField.text stringByAppendingString:d];
    if (![portField.text isEqual:@"65535"]) { NSLog(@"by address: port %@", portField.text); exit(1); }
    shot(@"02-by-address-port");
    portField.text = @"";
    // the address ends where the port does, however short it is
    CGFloat end = CGRectGetMinX([ip editingRectForBounds:ip.bounds]) + [ip.text sizeWithAttributes:@{NSFontAttributeName: ip.font}].width;
    if (fabs(ip.bounds.size.width - end) > 4) { NSLog(@"IPv4: ends at %g of %g", end, ip.bounds.size.width); exit(1); }
    shot(@"02-by-address-typed");
    // no port typed in: the host's own
    __block uint16_t port = 0;
    m.onConnect = ^(NSString *host, uint16_t p, NSString *name, BOOL byUser) { port = p; };
    [m connectByAddress];
    if (port != 47801) { NSLog(@"by address: port %d", port); exit(1); }
    m.onConnect = nil;
    // the page stays, with its way back, and says under the address what came of it
    UIView *back = [m valueForKey:@"back"];
    UILabel *hint = [m valueForKey:@"hint"];
    shot(@"02-by-address-connecting");
    if (back.hidden || ![hint.text isEqual:m.message]) { NSLog(@"by address: back %d, says %@", !back.hidden, hint.text); exit(1); }
    [m fail:[NSString stringWithFormat:NSLocalizedString(@"Could not reach %@.", nil), @"192.168.1.23"]];
    shot(@"02-by-address-failed");
    CGFloat red = 0, green = 0;
    [hint.textColor getRed:&red green:&green blue:NULL alpha:NULL];
    if (back.hidden || ![hint.text isEqual:m.message] || red < 2 * green) { NSLog(@"by address: the failure does not show"); exit(1); }
    [m goBack];
    if (m.message) { NSLog(@"by address: the failure follows to the computers: %@", m.message); exit(1); }
    shot(@"01-after-failure");
    // the page left before the answer: not on the computers either
    [m go:IPDMenuManual];
    [m connectByAddress];
    [m goBack];
    [m fail:@"late"];
    if (m.message) { NSLog(@"by address: a late failure shows on the computers"); exit(1); }
    // left and opened again before the answer: there it is
    [m go:IPDMenuManual];
    [m connectByAddress];
    [m goBack];
    [m go:IPDMenuManual];
    [m fail:@"late"];
    if (![((UILabel *)[m valueForKey:@"hint"]).text isEqual:@"late"]) { NSLog(@"by address: the failure is lost on the page opened again"); exit(1); }
    [m goBack];
    // asked for during a session and the menu closed: it opens on the address page, not on the computers
    m.connected = YES;
    [m go:IPDMenuComputers];
    [m go:IPDMenuManual];
    [m connectByAddress];
    m.hidden = YES;
    [m fail:@"late"];
    m.hidden = NO;
    if ([[m valueForKey:@"page"] integerValue] != IPDMenuManual || ![((UILabel *)[m valueForKey:@"hint"]).text isEqual:@"late"]) { NSLog(@"by address: a failure during a session goes to page %@", [m valueForKey:@"page"]); exit(1); }
    [m goBack];
    if (m.message) { NSLog(@"by address: the failure of a session's pick follows to the computers"); exit(1); }
    // disconnected before the answer: nothing more is said about it
    [m go:IPDMenuManual];
    [m connectByAddress];
    [m dropPick];
    if (m.message) { NSLog(@"by address: a dropped pick is still told"); exit(1); }
    m.connected = NO;
    [m goBack];
    // a computer picked from the list: there
    m.message = [NSString stringWithFormat:NSLocalizedString(@"Connecting to %@…", nil), @"Mac mini"];
    [m fail:[NSString stringWithFormat:NSLocalizedString(@"Could not reach %@.", nil), @"Mac mini"]];
    if (!m.message) { NSLog(@"a picked computer's failure does not show"); exit(1); }
    shot(@"01-failed");
    m.message = nil;

    m.connectedName = @"MacBook Pro";
    m.connected = YES;
    m.audioMode = 1;
    m.displayMode = 0;
    m.statsShown = YES;
    [m setRate:14 steps:@[@8, @14, @20] autoBars:5];
    m.statsLine = @"Wi-Fi · UDP · 1664×1248 · 60 fps  11.6/14 Mbit/s  latency 7.2 ms (p95 10.4)  capture+encode 2.4 ms  rtt 3.2 ms  dropped 0";
    m.overlayPreview = ^{ return [[NSAttributedString alloc] initWithString:[IPDHostPicker overlayLine:m.statsLine items:m.overlayItems]]; };
    [m addEvent:@"MacBook Pro · Wi-Fi"];
    shot(@"03-broadcast");
    [m pressIn:[m valueForKey:@"done"]];
    shot(@"03-close-pressed");
    [m pressOut:[m valueForKey:@"done"]];
    [m selectTab:1];
    shot(@"04-control");
    m.trackpad = m.locked = YES;
    m.pointerSpeed = 1;
    [m openPage:IPDMenuControls];
    shot(@"05-control-locked");
    m.trackpad = m.locked = NO;
    [m selectTab:2];
    shot(@"06-details");
    const IPDMenuPage pages[] = {IPDMenuComputers, IPDMenuTrusted, IPDMenuQuality, IPDMenuTimer, IPDMenuPosition, IPDMenuGestures, IPDMenuIndicators, IPDMenuDiagnostics, IPDMenuLog, IPDMenuAbout, IPDMenuLicenses};
    for (size_t i = 0; i < sizeof pages / sizeof pages[0]; i++) {
        [m openPage:IPDMenuHome];
        [m go:pages[i]];
        shot([NSString stringWithFormat:@"%02zu-page", 7 + i]);
    }
    // a host without the settings: only the mode and the timer
    [m selectTab:0];
    [m openPage:IPDMenuHome];
    [m setRate:0 steps:nil autoBars:0];
    m.audioMode = m.displayMode = -1;
    m.usb = YES;
    shot(@"18-old-host");
    m.audioMode = 0; m.displayMode = 1; m.streamMode = IPDStreamLowLatency; m.sleepMinutes = 60;
    [m setRate:40 steps:@[@8, @20, @40] autoBars:0];
    shot(@"19-cable");
    // many computers: the page stays on the screen and scrolls
    m.usb = NO;
    for (int i = 4; i <= 12; i++) {
        FakeService *s = [[FakeService alloc] initWithDomain:@"local." type:@"_ipd-host._tcp." name:i == 9 ? @"A computer with a very long name in the meeting room" : [NSString stringWithFormat:@"Computer %d", i]];
        s.ip = [NSString stringWithFormat:@"192.168.1.%d", 100 + i];
        s.known = i % 3 == 0;
        [m netServiceBrowser:[NSNetServiceBrowser new] didFindService:s moreComing:NO];
        if (i != 6 && i != 12) continue;
        for (int on = 1; on >= 0; on--) {
            m.connected = on;
            m.connectedName = on ? @"MacBook Pro" : nil;
            [m openPage:IPDMenuComputers];
            shot([NSString stringWithFormat:@"%d-hosts-%@", i, on ? @"connected" : @"not-connected"]);
            if (!CGRectContainsRect(screen.bounds, m.frame)) { NSLog(@"%d computers: the menu leaves the screen", i); exit(1); }
            // only the computers scroll: the last row is in sight as it is, and a computer more keeps the place
            UIScrollView *body = [m valueForKey:@"body"], *list = [m valueForKey:@"list"];
            if (body.contentSize.height > body.bounds.size.height) { NSLog(@"%d computers: the page itself scrolls", i); exit(1); }
            if (i == 12 && list.contentSize.height <= list.bounds.size.height) { NSLog(@"the computers do not scroll"); exit(1); }
            list.contentOffset = CGPointMake(0, 40);
            [m reloadPage];
            list = [m valueForKey:@"list"];
            if (i == 12 && list.contentOffset.y != 40) { NSLog(@"the computers jumped to %g", list.contentOffset.y); exit(1); }
            list.contentOffset = CGPointMake(0, 1e4);
            [m reloadPage];
            shot([NSString stringWithFormat:@"%d-hosts-%@-end", i, on ? @"connected" : @"not-connected"]);
            list = [m valueForKey:@"list"];
            list.contentOffset = CGPointZero;
        }
    }
}

// The questions over the menu and the picture.
static void drawAlerts(void) {
    IPDAlert *(^show)(NSString *, NSString *, NSString *) = ^(NSString *name, NSString *title, NSString *text) {
        IPDAlert *a = [IPDAlert alertWithTitle:title message:text];
        if ([name hasPrefix:@"code"]) { [a askCode]; if ([name hasSuffix:@"wrong"]) a.problem = [NSString stringWithFormat:NSLocalizedString(@"Incorrect code. Attempts left: %d.", nil), 2]; }
        if ([name isEqual:@"timer"]) {
            [a addButton:NSLocalizedString(@"Disconnect now", nil) kind:IPDAlertDanger action:nil];
            [a addButton:NSLocalizedString(@"Continue", nil) kind:IPDAlertMain action:nil];
        } else if ([name isEqual:@"cable"]) {
            [a addButton:NSLocalizedString(@"Charge only", nil) kind:IPDAlertPlain action:nil];
            [a addButton:NSLocalizedString(@"Switch", nil) kind:IPDAlertMain action:nil];
        } else {
            [a addButton:NSLocalizedString(@"Cancel", nil) kind:IPDAlertPlain action:nil];
            [a addButton:NSLocalizedString([name isEqual:@"forget"] ? @"Forget" : @"Connect", nil) kind:[name isEqual:@"forget"] ? IPDAlertDanger : IPDAlertMain action:nil];
        }
        [a askIn:screen];
        a.alpha = 1;
        if ([name hasPrefix:@"code"]) {
            UITextField *f = [a valueForKey:@"code"];
            for (NSString *d in [name hasSuffix:@"wrong"] ? @[] : @[@"2", @"4", @"4", @"5"]) [f.delegate textField:f shouldChangeCharactersInRange:NSMakeRange(f.text.length, 0) replacementString:d];
            if (![name hasSuffix:@"wrong"] && ![a.typed isEqual:@"244 5"]) { NSLog(@"code: %@", a.typed); exit(1); }
            // "Connect" waits for the sixth digit, and there is no seventh
            UIButton *go = [[a valueForKey:@"buttons"] lastObject];
            if (go.enabled) { NSLog(@"code: %@ is enough", a.typed); exit(1); }
            if (![name hasSuffix:@"wrong"]) {
                shot(@"alert-code-short");
                for (NSString *d in @[@"5", @"1", @"9"]) [f.delegate textField:f shouldChangeCharactersInRange:NSMakeRange(f.text.length, 0) replacementString:d];
                [f.delegate textField:f shouldChangeCharactersInRange:NSMakeRange(1, 0) replacementString:@"9"];
                if (![a.typed isEqual:@"244 551"] || !go.enabled) { NSLog(@"code: %@, button %d", a.typed, go.enabled); exit(1); }
                [f.delegate textField:f shouldChangeCharactersInRange:NSMakeRange(6, 1) replacementString:@""];
                if (go.enabled) { NSLog(@"code: the button stays after a deletion"); exit(1); }
                [f.delegate textField:f shouldChangeCharactersInRange:NSMakeRange(6, 0) replacementString:@"1"];
            }
        }
        shot([@"alert-" stringByAppendingString:name]);
        [a close];
        [a removeFromSuperview];
        return a;
    };
    show(@"timer", NSLocalizedString(@"Disconnect timer", nil), [NSString stringWithFormat:NSLocalizedString(@"The broadcast will be disconnected in %d s.", nil), 42]);
    NSString *code = [NSString stringWithFormat:NSLocalizedString(@"Type in the code “%@” shows.\n\nNo code there? Update ShowMyScreen on the computer.", nil), @"MacBook Pro"];
    show(@"code", NSLocalizedString(@"New computer", nil), code);
    show(@"code-wrong", NSLocalizedString(@"New computer", nil), code);
    show(@"code-forgotten", NSLocalizedString(@"The computer has forgotten this iPad", nil), code);
    show(@"cable", [NSString stringWithFormat:NSLocalizedString(@"Cable connected to “%@”", nil), @"A computer with a very long name in the meeting room"], NSLocalizedString(@"Show this computer's screen here?", nil));
    show(@"forget", NSLocalizedString(@"Forget this computer?", nil), [NSString stringWithFormat:@"MacBook Pro\n\n%@ %@", NSLocalizedString(@"The session over the cable will go on.", nil), NSLocalizedString(@"Connecting over Wi-Fi will need pairing again.", nil)]);
}

static void want(BOOL ok, NSString *what) { if (!ok) { NSLog(@"questions: %@", what); exit(1); } }

// Several questions at once: one on screen, each closed by itself, answered at the tap.
static void checkQuestions(void) {
    __block int said = 0;
    IPDAlert *(^make)(NSString *, int) = ^(NSString *title, int n) {
        IPDAlert *a = [IPDAlert alertWithTitle:title message:nil];
        [a addButton:@"No" kind:IPDAlertPlain action:^{ said = -n; }];
        [a addButton:@"Yes" kind:IPDAlertMain action:^{ said = n; }];
        return a;
    };
    void (^tap)(IPDAlert *, NSUInteger) = ^(IPDAlert *a, NSUInteger i) { [[a valueForKey:@"buttons"][i] sendActionsForControlEvents:UIControlEventTouchUpInside]; };
    IPDAlert *timer = make(@"timer", 1), *a = make(@"a", 2), *b = make(@"b", 3);
    timer.yields = YES;
    [timer askIn:screen];
    want(IPDAlert.shown == timer, @"the timer alone is shown");
    [a askIn:screen];
    [b askIn:screen];
    want(IPDAlert.shown == a, @"a question goes before the timer");
    tap(timer, 1);
    want(!said, @"a tap on one that is fading out counts for nothing");
    [timer close]; // the session ended meanwhile
    want(IPDAlert.shown == a, @"the timer closed leaves the question above it");
    [a close]; // timed out
    want(IPDAlert.shown == b && !said, @"a's timeout closes a, not b");
    tap(a, 1);
    want(!said, @"a tap after the timeout counts for nothing");
    tap(b, 0);
    want(said == -3 && !IPDAlert.shown, @"the answer counts at the tap");

    IPDAlert *code = make(@"code", 4);
    [code askCode];
    __weak IPDAlert *asked = code;
    code.check = ^BOOL { if ([asked.typed isEqual:@"244 551"]) return YES; [asked askAgain:@"wrong"]; return NO; };
    timer = make(@"timer", 1);
    timer.yields = YES;
    [timer askIn:screen];
    [code askIn:screen];
    IPDMaskField *f = [code valueForKey:@"code"];
    said = 0;
    [f change:NSMakeRange(0, 0) to:@"111111"];
    tap(code, 1);
    want(IPDAlert.shown == code && !said && !code.typed.length && code.problem.length, @"a wrong code keeps the question, its field empty");
    [f change:NSMakeRange(0, 0) to:@"244551"];
    [f change:NSMakeRange(1, 0) to:@"99"];
    want([code.typed isEqual:@"244 551"], @"pasting into a full code changes nothing");
    tap(code, 1);
    want(said == 4 && IPDAlert.shown == timer, @"the timer comes back after the question");
    [timer close];

    IPDMaskField *ip = [[IPDMaskField alloc] initWithFrame:CGRectMake(0, 0, 300, 40) mask:IPDMaskAddress font:[UIFont systemFontOfSize:20]];
    ip.text = @"192.168.1.10";
    [screen addSubview:ip];
    [ip change:NSMakeRange(4, 3) to:@"170"];
    NSInteger at = [ip offsetFromPosition:ip.beginningOfDocument toPosition:ip.selectedTextRange.start];
    want([ip.text isEqual:@"192.170.1.10"] && at == 7, [NSString stringWithFormat:@"the caret stays after the paste: %@ at %ld", ip.text, (long)at]);
    [ip removeFromSuperview];
    for (UIView *v in screen.subviews) if ([v isKindOfClass:IPDAlert.class]) [v removeFromSuperview];
    NSLog(@"questions: ok");
}

@interface PreviewDelegate : UIResponder <UIApplicationDelegate>
@end
@implementation PreviewDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)o {
    draw();
    drawAlerts();
    checkQuestions();
    exit(0);
}
@end

int main(int argc, char **argv) {
    @autoreleasepool { return UIApplicationMain(argc, argv, nil, @"PreviewDelegate"); }
}
