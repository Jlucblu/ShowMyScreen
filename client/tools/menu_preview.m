// The menu's pages rendered on the Mac (Mac Catalyst: the app's own UIKit code), to look at them before they
// reach the iPad: make menu-preview LANG_UI=ru → build/menu-*.png. The computers are made up.
#import "IPDHostPicker.h"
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
}

@interface PreviewDelegate : UIResponder <UIApplicationDelegate>
@end
@implementation PreviewDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)o {
    draw();
    exit(0);
}
@end

int main(int argc, char **argv) {
    @autoreleasepool { return UIApplicationMain(argc, argv, nil, @"PreviewDelegate"); }
}
