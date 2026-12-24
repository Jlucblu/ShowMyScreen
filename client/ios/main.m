#import <UIKit/UIKit.h>
#import "IPDClient.h"
#import "IPDCompat.h"
#import "IPDTouchMouse.h"
#import "IPDHostPicker.h"
#import "IPDAlert.h"
#import "IPDZoom.h"
#import "IPDPanel.h"
#import "IPDFloatingPanel.h"
#import "IPDKeyboard.h"
#import "IPDKeys.h"
#import "IPDSecure.h"
#import "IPDIcons.h"
#import "IPDSleepTimer.h"
#import "IPDPower.h"
#import "IPDAddress.h"

static NSString *const kStatsHiddenKey = @"statsHidden";
static NSString *const kLowLatencyKey = @"lowLatency"; // before the stream modes: YES = low latency
static NSString *const kStreamRateKey = @"streamRate";   // the bitrate cap chosen for the cable, Mbit/s (none: the host's own)
static NSString *const kStreamRateWifiKey = @"streamRateWifi"; // and for Wi-Fi
static NSString *const kStreamRateAutoKey = @"streamRateAuto"; // automatic: one choice for both links, above the two
static NSString *const kStreamModeKey = @"streamMode";   // IPDStreamMode
static NSString *const kTrackpadKey = @"trackpad";       // BOOL: one finger moves the cursor as on a trackpad
static NSString *const kPointerSpeedKey = @"pointerSpeed"; // float: 0 slow, 1 fast
static NSString *const kLastHostKey = @"ipd.lastHost"; // Bonjour name of the last Wi-Fi computer
static NSString *const kLastHostIdKey = @"lastHostId"; // the start of that computer's key (sessionHostId)
static NSString *const kLastAddressKey = @"lastAddress"; // [ip, port] the iPad reached it at: for where Bonjour does not
static NSString *const kAutoReturnKey = @"autoReturn"; // BOOL, default YES: back to the last computer by itself
static NSString *const kOverlayItemsKey = @"overlayShown"; // IPDOverlayItems, default all
static NSString *const kPanelSideKey = @"panelSide";   // the floating panel's side: -1 nearest edge, 0…3 top, right, bottom, left

@interface IPDVideoView : UIView
@end
@implementation IPDVideoView
+ (Class)layerClass { return [AVSampleBufferDisplayLayer class]; }
@end

@interface IPDViewController : UIViewController <IPDClientDelegate>
@end

@implementation IPDViewController {
    IPDClient *_client;
    IPDHostPicker *_picker;
    IPDKeyboard *_keyboard;
    NSNetService *_advert; // announces this iPad as _ipad-display._tcp
    NSString *_lastStatus; // what the client last reported, to tell it apart from our own messages
    BOOL _autoReturn;       // return to the last computer by itself (the menu)
    BOOL _sleepAnew;        // a computer was picked, or another one took over: its session starts with the disconnect timer off
    BOOL _userDisconnected; // "Disconnect" was tapped: no automatic return until a new session
    BOOL _autoPending;      // an automatic connection is scheduled
    NSTimer *_retry;
    NSDate *_lastAutoAttempt;
    NSDate *_autoHoldUntil; // the computer refused (no Screen Recording permission): no automatic return until then
    UILabel *_stats;
    NSString *_statsText;   // the host's last statistics line
    BOOL _statsHidden;      // the user turned the overlay off (remembered)
    IPDOverlayItems _overlayItems; // what it shows
    IPDTouchMouse *_mouse;
    UILabel *_toast;
    NSString *_modeToast;   // shown once the session restarted by the low-latency switch is back
    NSDate *_restartUntil;  // the switch restarts the session: no picker flash until then (the cable
                            // session ends first and the computer dials back ~0.5 s later)
    uint8_t _audioMode;
    BOOL _audioModeKnown;
    BOOL _lockAwait; // our lock was sent and the host has not reported it yet: its older reports do not count
    BOOL _lockMine, _lockHost; // view only: set here (kept for the app's life) / on the computer (the iPad cannot lift it)
    int _rate; // the bitrate cap in effect, Mbit/s (0: the host has no such setting)
    NSArray<NSNumber *> *_rateSteps; // the steps this link offers
    BOOL _rateWifi;  // ...and which link it is: each has its own choice
    int _rateAuto;   // 1: it follows the link, 0: fixed, -1: the host cannot
    BOOL _rateAsked; // a tap waits for the host's answer: tell the result
    int _displayMode; // what the iPad shows: -1 unknown (no session, or the host cannot switch), 0 second display, 1 mirroring
    UIControl *_sleepView;  // covers everything while the computer's screens sleep
    BOOL _dark;
    NSDate *_lastAutoConnect; // when an automatic return last went out (timer and Bonjour both start one)
    BOOL _userConnecting;   // connecting to a computer the user picked: no safety-net knocks meanwhile
    NSDate *_userPickedAt;  // when the user last picked a computer (the automatic return yields to it)
    NSUInteger _darkEpoch;  // counts dark spells, so a timer from an earlier one does nothing
    CGFloat _savedBrightness;
    BOOL _hostAsleep;       // what the computer last said; applied once the app is in front again
    BOOL _inBackground;
    UIBackgroundTaskIdentifier _bgTask; // keeps the session through a short trip to the background
    NSUInteger _bgEpoch;    // counts trips to the background, so a timer from an earlier one does nothing
    int _sleepMinutes;      // the disconnect timer (menu), 0 = off
    NSDate *_sleepFrom;     // its period runs from here: the session start, a touch, "Continue"
    NSDate *_sessionEndedAt; // when the last session ended: a short gap keeps the period, a long one does not
    NSTimer *_sleepTimer;   // one shot at the warning, then once a second through the countdown
    IPDAlert *_sleepAlert;
    NSTimer *_cornerTick;   // once a second while the timer runs: the time left in the corner
    UILabel *_corner;       // top right: the timer and the battery
    IPDPowerWatch _power;   // whether the cable really charges the iPad
    NSString *_powerLogged; // the last power line in the host log
    int _chargeCapable;     // the system's word on the cable, read at most every 5 s
    double _capableAt;
    IPDVideoView *_video;   // the picture: under everything else, the only thing a pinch zooms
    IPDZoom _zoom;
    IPDPinch _pinch;
    UIButton *_oneToOne;    // bottom right while zoomed: back to 1:1
    IPDFloatingPanel *_panel; // the three-finger hold during a session
    int _panelSide;
    BOOL _oneToOneShown;
}

- (void)loadView {
    UIView *v = [[UIView alloc] initWithFrame:UIScreen.mainScreen.bounds];
    v.backgroundColor = UIColor.blackColor;
    v.multipleTouchEnabled = YES;
    // the picture is its own view under the rest, so a pinch zooms it alone (the overlays keep their size);
    // touches go through it to the controller
    _video = [[IPDVideoView alloc] initWithFrame:v.bounds];
    _video.backgroundColor = UIColor.blackColor;
    _video.userInteractionEnabled = NO;
    ((AVSampleBufferDisplayLayer *)_video.layer).videoGravity = AVLayerVideoGravityResizeAspect;
    [v addSubview:_video];
    _zoom = ipd_zoom_identity();
    self.view = v;
}

- (void)viewDidLoad {
    [super viewDidLoad];
    _stats = [UILabel new];
    _stats.textColor = [UIColor colorWithRed:0.4 green:1 blue:0.4 alpha:1];
    _stats.font = [UIFont monospacedDigitSystemFontOfSize:12 weight:UIFontWeightRegular];
    _stats.userInteractionEnabled = NO;
    _statsHidden = [NSUserDefaults.standardUserDefaults boolForKey:kStatsHiddenKey];
    _stats.hidden = _statsHidden;
    [self.view addSubview:_stats];
    _corner = [UILabel new];
    _corner.userInteractionEnabled = NO;
    _corner.hidden = _statsHidden;
    [self.view addSubview:_corner];
    // the charging icon in the overlay: a computer's port does not always charge the iPad (see -charges)
    UIDevice.currentDevice.batteryMonitoringEnabled = YES;
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(showStats) name:UIDeviceBatteryStateDidChangeNotification object:nil];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(showStats) name:UIDeviceBatteryLevelDidChangeNotification object:nil];

    CGSize px = UIScreen.mainScreen.nativeBounds.size;
    _client = [[IPDClient alloc] initWithLayer:(AVSampleBufferDisplayLayer *)_video.layer port:IPD_DEFAULT_PORT loopbackOnly:NO];
    _client.delegate = self;
    _client.screenWidth = (uint16_t)MAX(px.width, px.height);
    _client.screenHeight = (uint16_t)MIN(px.width, px.height);
    _client.maxFps = 60;
    _client.screenScale = (uint8_t)UIScreen.mainScreen.nativeScale;
    _client.audioEnabled = YES;
    NSUserDefaults *ud = NSUserDefaults.standardUserDefaults;
    if ([ud objectForKey:kStreamModeKey]) _client.streamMode = (IPDStreamMode)[ud integerForKey:kStreamModeKey];
    else _client.streamMode = [ud boolForKey:kLowLatencyKey] ? IPDStreamLowLatency : IPDStreamQuality; // the old switch
    if (_client.streamMode > IPDStreamLowLatency) _client.streamMode = IPDStreamQuality;
    _client.deviceName = UIDevice.currentDevice.name;
    _mouse = [[IPDTouchMouse alloc] initWithView:_video client:_client]; // picture points: right at any zoom
    __weak IPDViewController *weakSelf = self;
    _mouse.onThreeFingerTap = ^{ [weakSelf cycleAudioMode]; };
    _mouse.onThreeFingerHold = ^(CGPoint where) { [weakSelf threeFingerHold:where]; };
    _mouse.onThreeFingerSwipe = ^(int dx, int dy) { [weakSelf threeFingerSwipe:dx dy:dy]; };
    _mouse.onPinch = ^(int phase, CGPoint c, CGFloat spread) { [weakSelf pinch:phase at:c spread:spread]; };
    _mouse.trackpad = [ud boolForKey:kTrackpadKey];
    _mouse.pointerSpeed = [ud objectForKey:kPointerSpeedKey] ? [ud floatForKey:kPointerSpeedKey] : 0.5f;
    _displayMode = -1;

    _picker = [[IPDHostPicker alloc] initWithFrame:CGRectMake(0, 0, 560, 440)];
    _autoReturn = _picker.autoReturn = [ud objectForKey:kAutoReturnKey] ? [ud boolForKey:kAutoReturnKey] : YES;
    _picker.onAutoReturn = ^(BOOL on) { [weakSelf setAutoReturn:on]; };
    _picker.onChoosing = ^{ [weakSelf choosingChanged]; };
    _picker.autoConnectName = [self returnName];
    _picker.onForget = ^(NSString *key, NSString *name) { [weakSelf forget:key name:name]; };
    _picker.onConnect = ^(NSString *host, uint16_t port, NSString *name, BOOL byUser) { [weakSelf connectTo:host port:port name:name byUser:byUser]; };
    _picker.onDisconnect = ^{ [weakSelf panelDisconnect]; };
    _picker.onRate = ^{ [weakSelf panelNextRate]; };
    _picker.onAudioMode = ^{ [weakSelf cycleAudioMode]; };
    _picker.trackpad = _mouse.trackpad;
    _picker.onTrackpad = ^(BOOL on) { [weakSelf setTrackpad:on]; };
    _picker.onLock = ^{ [weakSelf panelLock]; };
    _overlayItems = _picker.overlayItems = [ud objectForKey:kOverlayItemsKey] ? (IPDOverlayItems)[ud integerForKey:kOverlayItemsKey] & IPDOverlayAll : IPDOverlayAll;
    _picker.onOverlayItems = ^(IPDOverlayItems items) { [weakSelf setOverlayItems:items]; };
    _picker.overlayPreview = ^{ return [weakSelf overlayPreview]; };
    _picker.statsShown = !_statsHidden;
    _picker.onStats = ^(BOOL shown) { [weakSelf setStatsShown:shown]; };
    _picker.streamMode = _client.streamMode;
    _picker.onStreamMode = ^(IPDStreamMode mode) { [weakSelf setStreamMode:mode]; };
    _picker.onSleepTimer = ^(int minutes) { [weakSelf setSleepMinutes:minutes]; };
    NSUserDefaults *pd = NSUserDefaults.standardUserDefaults;
    _panelSide = [pd objectForKey:kPanelSideKey] ? (int)[pd integerForKey:kPanelSideKey] : IPD_SIDE_NEAREST;
    _picker.panelSide = _panelSide;
    _picker.onPanelSide = ^(int side) { [weakSelf setPanelSide:side]; };
    _picker.pointerSpeed = _mouse.pointerSpeed;
    _picker.onPointerSpeed = ^(float speed) {
        IPDViewController *s = weakSelf;
        if (!s) return;
        s->_mouse.pointerSpeed = speed;
        [ud setFloat:speed forKey:kPointerSpeedKey];
    };
    _picker.displayMode = -1;
    _picker.onDisplayMode = ^(int mode) { IPDViewController *s = weakSelf; [s->_client sendDisplayMode:(uint8_t)mode]; };
    _keyboard = [[IPDKeyboard alloc] initWithClient:_client];
    [self.view addSubview:_keyboard];
    [self.view addSubview:_picker];
    _picker.foreground = YES;
    [_picker startBrowsing];
    [self advertise];
    [self setRetrying:YES];

    _toast = [UILabel new];
    _toast.textColor = UIColor.whiteColor;
    _toast.backgroundColor = [UIColor colorWithWhite:0 alpha:0.7];
    _toast.font = [UIFont systemFontOfSize:20 weight:UIFontWeightMedium];
    _toast.textAlignment = NSTextAlignmentCenter;
    _toast.layer.cornerRadius = 12;
    _toast.layer.masksToBounds = YES;
    _toast.alpha = 0;
    _toast.userInteractionEnabled = NO;
    [self.view addSubview:_toast];
    _oneToOne = [UIButton buttonWithType:UIButtonTypeCustom];
    [_oneToOne setTitle:@"1:1" forState:UIControlStateNormal];
    _oneToOne.titleLabel.font = [UIFont systemFontOfSize:18 weight:UIFontWeightSemibold];
    _oneToOne.backgroundColor = [UIColor colorWithWhite:0.12 alpha:0.8];
    _oneToOne.layer.cornerRadius = 12;
    _oneToOne.alpha = 0;
    _oneToOne.hidden = YES;
    [_oneToOne addTarget:self action:@selector(zoomToOneToOne) forControlEvents:UIControlEventTouchUpInside];
    [self.view addSubview:_oneToOne];
    _panel = [[IPDFloatingPanel alloc] initWithFrame:CGRectZero];
    _panel.streamMode = _client.streamMode;
    _panel.statsShown = !_statsHidden;
    _panel.onMenu = ^{ [weakSelf panelMenu]; };
    _panel.onKeyboard = ^{ IPDViewController *s = weakSelf; [s->_panel hide]; [s showKeyboard]; };
    _panel.onStreamMode = ^{ [weakSelf panelNextStreamMode]; };
    _panel.onRate = ^{ [weakSelf panelNextRate]; };
    _panel.onStats = ^{ IPDViewController *s = weakSelf; [s setStatsShown:s->_statsHidden]; };
    _panel.onDisconnect = ^{ [weakSelf panelDisconnect]; };
    _panel.trackpad = _mouse.trackpad;
    _panel.onTrackpad = ^{ IPDViewController *s = weakSelf; [s setTrackpad:!s->_mouse.trackpad]; };
    _panel.onLock = ^{ [weakSelf panelLock]; };
    _panel.onHold = ^(NSInteger page) { [weakSelf showMenuPage:(IPDMenuPage)page]; };
    [self.view addSubview:_panel];
    NSNotificationCenter *nc = NSNotificationCenter.defaultCenter;
    [nc addObserver:self selector:@selector(keyboardFrameWillChange:) name:UIKeyboardWillChangeFrameNotification object:nil];
    [nc addObserver:self selector:@selector(willEnterForeground) name:UIApplicationWillEnterForegroundNotification object:nil];
    [nc addObserver:self selector:@selector(didEnterBackground) name:UIApplicationDidEnterBackgroundNotification object:nil];
    [_client start];
}

#pragma mark - picker

- (void)advertise {
    [_advert stop];
    _advert = [[NSNetService alloc] initWithDomain:@"local." type:@"_ipad-display._tcp." name:UIDevice.currentDevice.name port:IPD_DEFAULT_PORT];
    [_advert publish];
    [self updateAdvert];
}

// TXT record for computers that list iPads: id = this iPad's key prefix (paired or not), at / atn = the
// computer shown now (its id and name), absent when free; auto=1 when free and not disconnected by the
// user: the last computer may then knock by itself if the automatic return did not bring it back.
- (void)updateAdvert {
    if (!_advert) return;
    uint8_t pk[32];
    [IPDSecure.shared copyPublicKey:pk];
    NSMutableString *myId = [NSMutableString string];
    for (int i = 0; i < 8; i++) [myId appendFormat:@"%02x", pk[i]];
    NSMutableDictionary *t = [NSMutableDictionary dictionaryWithObject:[myId dataUsingEncoding:NSUTF8StringEncoding] forKey:@"id"];
    NSString *at = _client.sessionHostId;
    if (at) {
        t[@"at"] = [at dataUsingEncoding:NSUTF8StringEncoding];
        t[@"atn"] = [(_picker.connectedName ?: @"") dataUsingEncoding:NSUTF8StringEncoding];
    } else if (_autoReturn && !_userDisconnected && !_userConnecting && !_picker.choosing) {
        t[@"auto"] = [@"1" dataUsingEncoding:NSUTF8StringEncoding];
    }
    [_advert setTXTRecordData:[NSNetService dataFromTXTRecordDictionary:t]];
}

// How long a session survives in the background (a glance at another app, the lock button).
static const NSTimeInterval kBackgroundGrace = 30;

- (void)didEnterBackground {
    _inBackground = YES;
    [self leaveDark]; // gives the brightness back; dark again on return if the computer still sleeps
    _picker.foreground = NO;
    [_picker stopBrowsing];
    [_advert stop];
    if (!_client.connected) { [_client suspend]; return; }
    // keep the session for a while: iOS lets the network threads run under a background task
    [_client pauseMedia];
    NSUInteger epoch = ++_bgEpoch;
    _bgTask = [UIApplication.sharedApplication beginBackgroundTaskWithName:@"ipd.session" expirationHandler:^{
        [self endBackgroundGrace];
    }];
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(kBackgroundGrace * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
        if (self->_bgEpoch == epoch && self->_inBackground) [self endBackgroundGrace];
    });
}

// Away too long (or iOS wants the time back): end the session as before; the return reconnects.
- (void)endBackgroundGrace {
    _bgEpoch++;
    [_client suspend];
    [self endBackgroundTask];
}

- (void)endBackgroundTask {
    if (_bgTask == UIBackgroundTaskInvalid) return;
    [UIApplication.sharedApplication endBackgroundTask:_bgTask];
    _bgTask = UIBackgroundTaskInvalid;
}

- (void)willEnterForeground {
    _inBackground = NO;
    _bgEpoch++;
    _sleepFrom = _client.connected ? [NSDate date] : nil; // someone unlocked it: the period starts over
    [self endBackgroundTask];
    [_client resume];
    [_client resumeMedia];
    if (_client.connected && _hostAsleep) [self goDark];
    // back from the lock screen: look for computers again and return to the last one
    if (!_client.connected) {
        _picker.autoConnectName = [self returnName];
        // the session ended while in the background, where the client reports no status: the picker
        // still thought it was connected, which blocks the automatic return (and left a black screen)
        [self ipdClientStatusChanged:NSLocalizedString(@"Waiting for host…", nil)];
    }
    _picker.foreground = YES;
    if (!_picker.hidden) [_picker startBrowsing]; // during a session only once the panel is opened
    [self advertise];
}

// Like native apps: while the keyboard covers the bottom, slide the picture up so the spot last
// touched (usually the text field) stays visible. Touches still map correctly: UIKit accounts for
// the view's transform.
- (void)keyboardFrameWillChange:(NSNotification *)n {
    CGRect kb = [self.view.window convertRect:[n.userInfo[UIKeyboardFrameEndUserInfoKey] CGRectValue] fromWindow:nil];
    CGFloat screenH = self.view.window.bounds.size.height;
    CGFloat covered = MAX(0, screenH - kb.origin.y); // 0 when hidden; an undocked/split keyboard covers less
    if (kb.origin.y >= screenH || kb.size.height < 1) covered = 0;
    if (IPDAlert.shown) covered = 0; // the keyboard of a question (the pairing code): the alert moves by itself
    CGFloat shift = 0;
    if (covered > 0) {
        CGFloat visible = screenH - covered;
        CGFloat target = visible * 0.4; // put the touched spot in the upper part of what is left
        shift = MIN(covered, MAX(0, _mouse.lastTouch.y - target));
        // the menu's own fields (an address typed in): the page above the keyboard, its title still on screen
        if (!_picker.hidden) shift = MAX(0, MIN(CGRectGetMaxY(_picker.frame) + 12 - visible, CGRectGetMinY(_picker.frame) - 12));
    }
    NSTimeInterval d = [n.userInfo[UIKeyboardAnimationDurationUserInfoKey] doubleValue];
    [UIView animateWithDuration:d animations:^{ self.view.transform = CGAffineTransformMakeTranslation(0, -shift); }];
}

- (void)showKeyboard {
    if (_client.inputLocked) return;
    _picker.hidden = YES;
    [_keyboard show];
}

#pragma mark - floating panel

// a three-finger hold: the panel during a session (at the chosen side, or the edge nearest the fingers);
// without one, the menu with the computers
- (void)threeFingerHold:(CGPoint)where {
    if (!_client.connected) { [self showPicker]; return; }
    _picker.hidden = YES;
    CGSize b = self.view.bounds.size;
    [_panel showAtSide:ipd_panel_side(_panelSide, where.x, where.y, b.width, b.height)];
}

- (void)setPanelSide:(int)side {
    _panelSide = side;
    [NSUserDefaults.standardUserDefaults setInteger:side forKey:kPanelSideKey];
}

- (void)panelMenu {
    [_panel hide];
    [self showPicker];
}

- (void)panelNextStreamMode {
    IPDStreamMode m = _client.streamMode;
    // the needle steps right: sharpness → balance → low latency, then back to sharpness
    IPDStreamMode next = m == IPDStreamQuality ? IPDStreamBalanced : m == IPDStreamBalanced ? IPDStreamLowLatency : IPDStreamQuality;
    _picker.streamMode = next; // the menu's speedometer too
    [self setStreamMode:next];
}

- (void)panelNextRate {
    int steps[3], n = 0;
    for (NSNumber *x in _rateSteps) if (n < 3) steps[n++] = x.intValue;
    if (!_rate || !n) return;
    int next = ipd_rate_tap(_rate, _rateAuto, steps, n);
    NSUserDefaults *d = NSUserDefaults.standardUserDefaults;
    if (next != IPD_RATE_AUTO) [d setInteger:next forKey:_rateWifi ? kStreamRateWifiKey : kStreamRateKey]; // the step comes back after automatic
    if (_rateAuto >= 0) [d setBool:next == IPD_RATE_AUTO forKey:kStreamRateAutoKey]; // a host without it does not end it
    _rateAsked = YES;
    [_client sendStreamRate:(uint8_t)next];
}

// A toast for a choice: the open menu shows it by itself.
- (void)showChoice:(NSString *)text {
    [_picker addEvent:text];
    if (_picker.hidden) [self showToast:text];
}

- (void)ipdClientStreamRate:(int)mbit steps:(NSArray<NSNumber *> *)steps wifi:(BOOL)wifi automatic:(int)automatic {
    BOOL first = _rate == 0;
    _rate = mbit;
    _rateSteps = steps;
    _rateWifi = wifi;
    _rateAuto = automatic;
    int bars = automatic != 1 ? 0 : wifi ? IPD_AUTO_BARS_WIFI : IPD_AUTO_BARS_CABLE;
    [_panel setRate:mbit steps:steps autoBars:bars];
    [_picker setRate:mbit steps:steps autoBars:bars];
    if (_rateAsked) [self showChoice:automatic == 1 ? NSLocalizedString(@"Stream: automatic", nil) : [NSString stringWithFormat:NSLocalizedString(@"Stream: up to %d Mbit/s", nil), mbit]];
    _rateAsked = NO;
    if (!first) return;
    // a new session starts with the host's own cap: the user's choice goes out once
    NSUserDefaults *d = NSUserDefaults.standardUserDefaults;
    for (NSString *key in @[kStreamRateKey, kStreamRateWifiKey]) { // automatic was kept per link before 2026-12-23
        if ([d integerForKey:key] != IPD_RATE_AUTO) continue;
        [d setBool:YES forKey:kStreamRateAutoKey];
        [d removeObjectForKey:key];
    }
    int v[3], n = 0;
    for (NSNumber *x in steps) if (n < 3) v[n++] = x.intValue;
    int want = ipd_rate_want([d boolForKey:kStreamRateAutoKey], automatic, (int)[d integerForKey:wifi ? kStreamRateWifiKey : kStreamRateKey], mbit, v, n);
    if (want) [_client sendStreamRate:(uint8_t)want];
}

- (void)setTrackpad:(BOOL)on {
    if (_panel.locked) { // from the menu: the switch goes back
        [self showToast:NSLocalizedString(@"Turn view only off first", nil)];
        return;
    }
    _mouse.trackpad = on;
    _panel.trackpad = on;
    _picker.trackpad = on;
    [NSUserDefaults.standardUserDefaults setBool:on forKey:kTrackpadKey];
    [self showChoice:on ? NSLocalizedString(@"Trackpad", nil) : NSLocalizedString(@"Direct touch", nil)];
}

#pragma mark - view only

// The panel's padlock: locks or lifts the iPad's own lock; the computer's lock cannot be lifted here.
- (void)panelLock {
    if (_lockHost) {
        [self showToast:NSLocalizedString(@"Locked on the computer", nil)];
        return;
    }
    _lockMine = !_lockMine;
    [self sendLock];
    [self applyLock];
    [self showChoice:_lockMine ? NSLocalizedString(@"Input blocked", nil) : NSLocalizedString(@"Input on", nil)];
}

- (void)sendLock {
    [_client sendInputLock:_lockMine];
    _lockAwait = YES;
}

- (void)applyLock {
    BOOL locked = _lockMine || _lockHost;
    _client.inputLocked = locked;
    _panel.locked = locked;
    _picker.locked = locked;
    if (locked && _keyboard.shown) [_keyboard hide];
}

- (void)ipdClientInputLock:(uint8_t)flags {
    BOOL host = (flags & 2) != 0;
    if (host != _lockHost)
        [self showToast:host ? NSLocalizedString(@"Locked on the computer", nil) : NSLocalizedString(@"Unlocked on the computer", nil)];
    _lockHost = host;
    BOOL mine = (flags & 1) != 0;
    // a report the host sent before it read our lock (the session's first one, a toggle in flight) would
    // flip the padlock back for a moment; once it reports ours, later reports count again — then a 0 here
    // means the computer lifted ours with its own
    if (_lockAwait && mine == _lockMine) _lockAwait = NO;
    if (!_lockAwait) _lockMine = mine;
    [self applyLock];
}

- (void)ipdClientDisplayMode:(uint8_t)mode {
    BOOL show = _displayMode >= 0 && mode != _displayMode; // not on connect, only when it changes
    _displayMode = mode;
    _picker.displayMode = mode;
    if (show) [self showChoice:mode == 1 ? NSLocalizedString(@"Screen: mirroring", nil) : NSLocalizedString(@"Screen: second display", nil)];
}

- (void)panelDisconnect {
    IPDAlert *a = [IPDAlert alertWithTitle:NSLocalizedString(@"Disconnect from the computer?", nil) message:nil];
    [a addButton:NSLocalizedString(@"Cancel", nil) kind:IPDAlertPlain action:nil];
    __weak IPDViewController *weakSelf = self;
    [a addButton:NSLocalizedString(@"Disconnect", nil) kind:IPDAlertDanger action:^{
        IPDViewController *s = weakSelf;
        if (!s) return;
        [s->_panel hide];
        [s disconnect];
    }];
    [self ask:a];
}

- (void)showMenuPage:(IPDMenuPage)page {
    [self showPicker];
    [_picker openPage:page];
}

- (void)showPicker {
    [_panel hide];
    _picker.connected = _client.connected;
    _picker.hidden = NO;
    [self.view bringSubviewToFront:_picker];
}

// While disconnected, try every 3 s to return to the last computer (if it is on the network); during a
// session the timer is off (one wake-up less every 3 s).
- (void)setRetrying:(BOOL)on {
    if (on == (_retry != nil)) return;
    [_retry invalidate];
    _retry = nil;
    if (!on) return;
    __weak IPDViewController *weakSelf = self;
    _retry = ipdTimer(3, YES, ^{ [weakSelf tryAutoReturn]; });
    _retry.tolerance = 0.5; // lets iOS group the wake-up with others
}

// The user picked a computer and its connection is still under way: the automatic return to the last
// one waits, or it would take the iPad elsewhere first. Bounded: not every failure of a pick is reported.
- (BOOL)userPickPending {
    if (_picker.choosing) return YES;
    return _userConnecting && _userPickedAt && -_userPickedAt.timeIntervalSinceNow < 20;
}

// The computer to return to by itself; nil: the user turned that off.
- (NSString *)returnName {
    return _autoReturn ? [NSUserDefaults.standardUserDefaults stringForKey:kLastHostKey] : nil;
}

- (void)setAutoReturn:(BOOL)on {
    _autoReturn = on;
    if (!on) [_client cancelAutomaticDials];
    [NSUserDefaults.standardUserDefaults setBool:on forKey:kAutoReturnKey];
    if (!on) _picker.autoConnectName = nil;
    [self updateAdvert]; // the computer may knock by itself, or not
    if (on) [self tryAutoReturn];
}

- (void)forget:(NSString *)key name:(NSString *)name {
    // the running session rests on the pairing over Wi-Fi only: the cable needs none and goes on
    NSString *now = _client.sessionHostId;
    NSString *text = NSLocalizedString(@"Connecting over Wi-Fi will need pairing again.", nil);
    if (now.length && [key hasPrefix:now])
        text = [NSString stringWithFormat:@"%@ %@", _picker.usb ? NSLocalizedString(@"The session over the cable will go on.", nil) : NSLocalizedString(@"The session will end.", nil), text];
    text = [NSString stringWithFormat:@"%@\n\n%@", name, text];
    IPDAlert *a = [IPDAlert alertWithTitle:NSLocalizedString(@"Forget this computer?", nil) message:text];
    [a addButton:NSLocalizedString(@"Cancel", nil) kind:IPDAlertPlain action:nil];
    __weak IPDViewController *weakSelf = self;
    [a addButton:NSLocalizedString(@"Forget", nil) kind:IPDAlertDanger action:^{
        IPDViewController *s = weakSelf;
        if (!s) return;
        [s dropPairing:key name:name];
        NSString *at = s->_picker.usb ? nil : s->_client.sessionHostId;
        if (at.length && [key hasPrefix:at]) [s disconnect];
        else [s updateAdvert];
        [s->_picker reloadPage];
    }];
    [self ask:a];
}

- (void)dropPairing:(NSString *)key name:(NSString *)name {
    if (IPDSecure.shared.trustedHosts[key]) {
        [IPDSecure.shared forgetKey:key];
        [_picker addEvent:[NSString stringWithFormat:NSLocalizedString(@"Pairing removed · %@", nil), name]];
    }
    // nothing to return to by itself any more, if it was the last one
    NSUserDefaults *ud = NSUserDefaults.standardUserDefaults;
    NSString *last = [ud stringForKey:kLastHostIdKey];
    if (last.length ? [key hasPrefix:last] : [name isEqualToString:[ud stringForKey:kLastHostKey]]) {
        for (NSString *k in @[kLastHostKey, kLastHostIdKey, kLastAddressKey]) [ud removeObjectForKey:k];
        _picker.autoConnectName = nil;
        [_client cancelAutomaticDials];
    }
}

// The computer has forgotten this iPad (or never knew it) and they did not pair: the iPad forgets it too. The list then says
// "New", and nothing returns there by itself to be refused again.
- (void)ipdClientPairingRefusedBy:(NSString *)host key:(NSString *)key {
    [self dropPairing:key name:host];
    [self updateAdvert];
    [_picker reloadPage];
}

- (void)choosingChanged {
    if (_picker.resolving) { // the pick before it, still being dialed, is off
        [_client cancelDials];
        _userConnecting = NO;
        _sleepAnew = NO;
    } else if (_picker.choosing) {
        [_client cancelAutomaticDials];
    }
    [self updateAdvert];
}

- (void)tryAutoReturn {
    [_picker checkChoosing]; // an address page left open: over after a while
    NSString *last = [self returnName];
    if (_client.connected || _userDisconnected || _autoPending || !last || self.userPickPending) return;
    if (_lastAutoAttempt && -_lastAutoAttempt.timeIntervalSinceNow < 6) return; // one attempt at a time (setup takes seconds)
    if (_autoHoldUntil.timeIntervalSinceNow > 0) return; // the computer said it cannot show its screen yet
    _lastAutoAttempt = [NSDate date];
    _picker.autoConnectName = last;
    if ([_picker autoConnectIfVisible]) return;
    // not announced or not resolved here (another subnet): the address it was reached at
    NSArray *at = [NSUserDefaults.standardUserDefaults arrayForKey:kLastAddressKey];
    if (at.count == 2) [self returnTo:[at[0] description] port:(uint16_t)[at[1] intValue] name:last remembered:YES];
}

// What belongs to one session. Also on connecting: a switch may not report the end of the one before.
- (void)resetSession {
    _displayMode = -1; // the next computer says whether it can switch
    _rate = 0; // and whether it has the bitrate cap
    _rateSteps = nil;
    _rateAsked = NO;
    [_panel setRate:0 steps:nil autoBars:0];
    [_picker setRate:0 steps:nil autoBars:0];
    _audioModeKnown = NO;
    _picker.audioMode = -1;
    _picker.statsLine = nil;
    _picker.displayMode = -1;
    _lockHost = NO; // the next computer says whether it holds a lock
    [self applyLock];
}

- (void)ipdClientConnectedTo:(NSString *)host usb:(BOOL)usb {
    // remember the computer whichever way we reached it: the cable's computer is the one to return to
    NSUserDefaults *ud = NSUserDefaults.standardUserDefaults;
    uint16_t port = 0;
    NSString *last = [ud stringForKey:kLastHostKey];
    if (last && ![last isEqualToString:host]) _sleepAnew = YES; // the cable or a knock brought another computer
    NSString *hostId = _client.sessionHostId, *ip = usb ? nil : [_client sessionAddress:&port];
    // the address goes with the computer: renewed by a dial, kept if this computer came by itself or by cable
    if (ip && port) [ud setObject:@[ip, @(port)] forKey:kLastAddressKey];
    else if (!hostId || ![hostId isEqualToString:[ud stringForKey:kLastHostIdKey]]) [ud removeObjectForKey:kLastAddressKey];
    [ud setObject:host forKey:kLastHostKey];
    if (hostId) [ud setObject:hostId forKey:kLastHostIdKey];
    else [ud removeObjectForKey:kLastHostIdKey];
    [self resetSession];
    _picker.hostAddress = ip;
    _picker.hostPort = port;
    _picker.usb = usb;
    _picker.connectedName = host;
    [_picker addEvent:[NSString stringWithFormat:@"%@ · %@", host, usb ? @"USB" : @"Wi-Fi"]];
    _autoHoldUntil = nil;
    _userDisconnected = NO;
    _userConnecting = NO;
    _lockAwait = NO;
    if (_lockMine) [self sendLock]; // the host starts each session open
    [self updateAdvert];
    _powerLogged = nil; // each session's log says what charges the iPad
}

#pragma mark - sleeping with the computer

// The computer's screens went to sleep: go dark too and let the iPad lock itself after its auto-lock
// time. The first touch only wakes the computer (it is not a click).
- (void)ipdClientHostAsleep:(BOOL)asleep {
    _hostAsleep = asleep;
    if (_inBackground) return; // never dim the screen under another app
    if (asleep) [self goDark];
    else [self leaveDark];
}

- (void)goDark {
    if (_dark || IPDAlert.asking) return; // a question stays in sight; dark once it is answered
    _dark = YES;
    _darkEpoch++;
    if (!_sleepView) {
        _sleepView = [UIControl new];
        _sleepView.backgroundColor = UIColor.blackColor;
        _sleepView.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
        [_sleepView addTarget:self action:@selector(sleepTouched) forControlEvents:UIControlEventTouchDown];
    }
    UIView *top = self.view.window ?: self.view; // the window: the picture may be shifted for the keyboard
    _sleepView.frame = top.bounds;
    [top addSubview:_sleepView];
    _savedBrightness = UIScreen.mainScreen.brightness;
    UIScreen.mainScreen.brightness = 0;
    UIApplication.sharedApplication.idleTimerDisabled = NO;
    [_client log:@"computer asleep: screen dark"];
}

- (void)leaveDark {
    if (!_dark) return;
    _dark = NO;
    [_sleepView removeFromSuperview];
    UIScreen.mainScreen.brightness = _savedBrightness;
    UIApplication.sharedApplication.idleTimerDisabled = _client.connected;
}

- (void)sleepTouched {
    if (!_client.connected) { [self leaveDark]; return; } // nothing to wake: show the picker
    [_client sendWake];
    // the computer answers by waking its screens; if it cannot (it went to sleep completely), light up anyway
    NSUInteger epoch = _darkEpoch;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 5 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
        if (self->_darkEpoch == epoch) [self leaveDark]; // not if the computer woke and has gone to sleep again since
    });
}

// Automatic return to the last computer. remembered: by the address it had, so only if it is still that computer.
- (void)returnTo:(NSString *)host port:(uint16_t)port name:(NSString *)name remembered:(BOOL)remembered {
    // give the cable a moment to reconnect first
    if (_autoPending) return;
    if (_autoHoldUntil.timeIntervalSinceNow > 0) return; // that computer cannot show its screen yet (Bonjour finds it again and again)
    _autoPending = YES;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 1500 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
        self->_autoPending = NO;
        if (self->_lastAutoConnect && -self->_lastAutoConnect.timeIntervalSinceNow < 5) return; // one at a time
        if ([name isEqualToString:[self returnName]] && !self->_client.connected && !self->_userDisconnected && !self.userPickPending) {
            self->_lastAutoConnect = [NSDate date];
            [self->_client log:[NSString stringWithFormat:@"automatic return to %@", name]];
            NSString *hostId = [NSUserDefaults.standardUserDefaults stringForKey:kLastHostIdKey];
            if (!remembered) [self->_client connectToHost:host port:port byUser:NO];
            else if (hostId) [self->_client returnToHost:host port:port expecting:hostId];
        }
    });
}

- (void)connectTo:(NSString *)host port:(uint16_t)port name:(NSString *)name byUser:(BOOL)byUser {
    if (!byUser) { [self returnTo:host port:port name:name remembered:NO]; return; }
    _userDisconnected = NO;
    _userConnecting = YES;
    _userPickedAt = [NSDate date];
    _picker.autoConnectName = nil; // a pending automatic return must not overtake the pick
    _sleepAnew = YES; // until then the running session keeps its own
    [self updateAdvert]; // the last computer stays the one to return to until this one answers
    _picker.message = [NSString stringWithFormat:NSLocalizedString(@"Connecting to %@…", nil), name];
    [_picker addEvent:_picker.message];
    [_client connectToHost:host port:port byUser:YES];
}

- (void)disconnect {
    [self stayDisconnected];
    [_client disconnect]; // and every dial under way
}

// No automatic return until the user picks a computer or plugs in a cable, or a computer knocks.
- (void)stayDisconnected {
    _userDisconnected = YES;
    [self keepSleepMinutes:0];
    [self updateAdvert];
    _picker.autoConnectName = nil;
    _userConnecting = NO; // a computer picked and not reached yet: that is off as well
    _sleepAnew = NO;
    [_picker dropPick];
}

// "Disconnect" in the computer's menu: as if it was tapped here.
- (void)ipdClientEndedByHost {
    _userDisconnected = YES;
    if (self.userPickPending) return; // on its way to another computer already
    [self stayDisconnected];
    [_client cancelAutomaticDials];
    _picker.message = NSLocalizedString(@"The session was ended on the computer.", nil);
    [_picker addEvent:_picker.message];
}

- (void)ipdClientHostNotAllowed {
    // the user has to act on the computer first; then try again now and then (a cable session comes
    // back by itself: the computer dials once it is allowed)
    _autoHoldUntil = [NSDate dateWithTimeIntervalSinceNow:30];
}

- (void)ipdClientConnectFailed:(NSString *)reason {
    _userConnecting = NO;
    _sleepAnew = NO;
    [self updateAdvert];
    [_picker fail:reason];
    [_picker addEvent:reason];
    [self showPicker];
}

- (id)ipdClientSwitchRequestFrom:(NSString *)host reply:(void (^)(BOOL))reply {
    IPDAlert *a = [IPDAlert alertWithTitle:[NSString stringWithFormat:NSLocalizedString(@"Cable connected to “%@”", nil), host]
                                   message:NSLocalizedString(@"Show this computer's screen here?", nil)];
    [a addButton:NSLocalizedString(@"Charge only", nil) kind:IPDAlertPlain action:^{ reply(NO); }];
    [a addButton:NSLocalizedString(@"Switch", nil) kind:IPDAlertMain action:^{ reply(YES); }];
    [self ask:a];
    return a;
}

// One question at a time, lit: on a black screen it would go unseen.
- (void)ask:(IPDAlert *)a {
    __weak IPDViewController *weakSelf = self;
    [IPDAlert setOnAsking:^(BOOL asking) {
        IPDViewController *s = weakSelf;
        if (asking) [s leaveDark];
        else if (s && s->_hostAsleep && s->_client.connected && !s->_inBackground) [s goDark]; // put off by the question
    }];
    [a askIn:self.view.window ?: self.view]; // the window: the picture may be shifted for the keyboard
}

- (id)ipdClientKnockFrom:(NSString *)host reply:(void (^)(BOOL))reply {
    IPDAlert *a = [IPDAlert alertWithTitle:[NSString stringWithFormat:NSLocalizedString(@"“%@” wants to show its screen here", nil), host]
                                   message:NSLocalizedString(@"Switch from the current computer?", nil)];
    [a addButton:NSLocalizedString(@"Stay", nil) kind:IPDAlertPlain action:^{ reply(NO); }];
    [a addButton:NSLocalizedString(@"Switch", nil) kind:IPDAlertMain action:^{ reply(YES); }];
    [self ask:a];
    return a;
}

- (void)viewDidLayoutSubviews {
    [super viewDidLayoutSubviews];
    CGSize b = self.view.bounds.size;
    _picker.center = CGPointMake(b.width / 2, b.height / 2);
    [_stats sizeToFit];
    _stats.frame = CGRectMake(6, 4, _stats.frame.size.width, _stats.frame.size.height);
    [_corner sizeToFit];
    _corner.frame = CGRectMake(b.width - _corner.frame.size.width - 8, 4, _corner.frame.size.width, _corner.frame.size.height);
    _video.bounds = CGRectMake(0, 0, b.width, b.height); // bounds and center: the frame is undefined under a zoom
    _video.center = CGPointMake(b.width / 2, b.height / 2);
    [self applyZoom];
    _oneToOne.frame = CGRectMake(b.width - 16 - 64, b.height - 16 - 48, 64, 48);
}

#pragma mark - pinch to zoom (the iPad's own picture; the computer's screen does not change)

- (void)pinch:(int)phase at:(CGPoint)c spread:(CGFloat)spread {
    CGSize b = self.view.bounds.size;
    if (phase == 1) ipd_pinch_begin(&_pinch, _zoom, c.x, c.y, spread);
    else if (phase == 2) { _zoom = ipd_pinch_update(&_pinch, c.x, c.y, spread, b.width, b.height); [self applyZoom]; }
}

// scale · q + t on screen, as a transform about the view's center
- (void)applyZoom {
    CGSize b = self.view.bounds.size;
    CGFloat z = _zoom.scale, cx = b.width / 2, cy = b.height / 2;
    _video.transform = CGAffineTransformMake(z, 0, 0, z, _zoom.tx - cx * (1 - z), _zoom.ty - cy * (1 - z));
    BOOL zoomed = ipd_zoom_zoomed(_zoom);
    if (zoomed == _oneToOneShown) return;
    _oneToOneShown = zoomed;
    if (zoomed) {
        _oneToOne.hidden = NO;
        [UIView animateWithDuration:0.15 animations:^{ self->_oneToOne.alpha = 1; }];
    } else {
        // back to 1:1 (the button or a pinch): the button fades right away
        // after a pause, once the picture is back (the button's own animation takes 0.25 s)
        [UIView animateWithDuration:0.3 delay:0.3 options:UIViewAnimationOptionBeginFromCurrentState
                         animations:^{ self->_oneToOne.alpha = 0; } completion:^(BOOL done) {
            if (!self->_oneToOneShown) self->_oneToOne.hidden = YES;
        }];
    }
}

- (void)zoomToOneToOne {
    _zoom = ipd_zoom_identity();
    [UIView animateWithDuration:0.25 animations:^{ [self applyZoom]; }];
}

// Like the Mac trackpad: swipe left/right switches desktops and full-screen apps, up opens Mission
// Control, down shows the current app's windows (the standard Ctrl+arrow shortcuts).
- (void)threeFingerSwipe:(int)dx dy:(int)dy {
    uint16_t key = dx < 0 ? HID_RIGHT : dx > 0 ? HID_LEFT : dy < 0 ? HID_UP : HID_DOWN;
    [_client sendKey:key modifiers:MOD_CTRL];
}

// toggles between the iPad and the computer
- (void)cycleAudioMode {
    [_client sendAudioMode:_audioMode == 1 ? 0 : 1];
}

- (void)ipdClientAudioMode:(uint8_t)mode {
    BOOL show = _audioModeKnown && mode != _audioMode; // not on connect, only when it changes
    _audioMode = mode;
    _audioModeKnown = YES;
    _picker.audioMode = mode;
    if (show) [self showChoice:[self audioModeName:mode]];
}

- (NSString *)audioModeName:(uint8_t)mode {
    switch (mode) {
        case 1: return NSLocalizedString(@"Sound: iPad", nil);
        default: return NSLocalizedString(@"Sound: computer", nil);
    }
}

- (void)showToast:(NSString *)text {
    _toast.text = text;
    CGSize s = [_toast sizeThatFits:CGSizeMake(600, 60)];
    CGSize b = self.view.bounds.size;
    CGRect f = CGRectMake((b.width - s.width - 40) / 2, b.height - s.height - 80, s.width + 40, s.height + 20);
    // the panel at the bottom: above it, not over its buttons
    if (_panel.shown && CGRectIntersectsRect(f, CGRectInset(_panel.frame, -12, -12))) f.origin.y = CGRectGetMinY(_panel.frame) - f.size.height - 16;
    _toast.frame = f;
    [self.view bringSubviewToFront:_toast];
    [_toast.layer removeAllAnimations];
    _toast.alpha = 1;
    [UIView animateWithDuration:0.4 delay:1.4 options:0 animations:^{ self->_toast.alpha = 0; } completion:nil];
}

// The code is on the computer's screen only, and has to be typed in here: "Allow" alone would let in any
// computer that calls itself by a known name.
- (id)ipdClientPairingRequestFrom:(NSString *)host code:(NSString *)code forgotten:(BOOL)forgotten reply:(void (^)(BOOL))reply {
    IPDAlert *a = [IPDAlert alertWithTitle:forgotten ? NSLocalizedString(@"The computer has forgotten this iPad", nil) : NSLocalizedString(@"New computer", nil)
                                   message:[NSString stringWithFormat:NSLocalizedString(@"Type in the code “%@” shows.\n\nNo code there? Update ShowMyScreen on the computer.", nil), host]];
    [a askCode];
    __weak IPDAlert *asked = a;
    __block int tries = 3;
    __block BOOL right = NO;
    a.check = ^BOOL {
        right = ipd_code_matches(asked.typed.UTF8String, code.UTF8String);
        if (right || --tries <= 0) return YES; // the third wrong one declines
        [asked askAgain:[NSString stringWithFormat:NSLocalizedString(@"Incorrect code. Attempts left: %d.", nil), tries]];
        return NO;
    };
    [a addButton:NSLocalizedString(@"Cancel", nil) kind:IPDAlertPlain action:^{ reply(NO); }];
    [a addButton:NSLocalizedString(@"Connect", nil) kind:IPDAlertMain action:^{ reply(right); }];
    [self ask:a];
    return a;
}

- (void)ipdClientPromptFinished:(id)question {
    [(IPDAlert *)question close];
}

- (BOOL)prefersStatusBarHidden { return YES; }
- (UIInterfaceOrientationMask)supportedInterfaceOrientations { return UIInterfaceOrientationMaskLandscape; }

// Empty status = connected: hide the picker. Otherwise show it with the status line.
- (void)ipdClientStatusChanged:(NSString *)status {
    BOOL ours = _picker.message.length && ![_picker.message isEqualToString:_lastStatus]; // "Connecting…", errors
    _lastStatus = status;
    if (status.length == 0) {
        _picker.hidden = YES;
        _picker.connected = YES;
        _picker.message = nil;
        [self setRetrying:NO];
        UIApplication.sharedApplication.idleTimerDisabled = !_dark; // a monitor does not lock by itself
        if (_modeToast) { [self showToast:_modeToast]; _modeToast = nil; }
        // a reconnect by itself (the computer's screens slept and woke, a low-latency restart) keeps the timer and
        // its period: only a touch, "Continue", the menu or the lock screen start it over. A new session starts with it off
        [self keepSleepMinutes:ipd_sleep_kept(_sleepMinutes, _sleepAnew, _sessionEndedAt ? -_sessionEndedAt.timeIntervalSinceNow : 0)];
        if (!_sleepFrom) _sleepFrom = [NSDate date];
        _sleepAnew = NO;
        _sessionEndedAt = nil;
        _restartUntil = nil;
        [self armSleepTimer];
        return;
    }
    if (_picker.connected) {
        _sessionEndedAt = [NSDate date];
        [_picker addEvent:NSLocalizedString(@"Session ended", nil)];
    }
    _picker.connected = NO;
    [self resetSession];
    [_panel hide];
    _picker.connectedName = nil;
    [self armSleepTimer]; // no session: off, and the countdown alert goes away
    [self setRetrying:YES];
    // no session: the screen may sleep (auto-lock); the automatic return still runs while it is on
    UIApplication.sharedApplication.idleTimerDisabled = NO;
    [self updateAdvert];
    if (!ours) _picker.message = status;
    NSTimeInterval left = _restartUntil.timeIntervalSinceNow;
    if (left > 0) {
        // keep the last picture while the switch brings the session back; the picker only if it does not
        __weak IPDViewController *weakSelf = self;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(left * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
            IPDViewController *s = weakSelf;
            if (!s || s->_picker.connected) return;
            s->_restartUntil = nil;
            [s->_client clearPicture];
            [s showPicker];
        });
    } else {
        [self showPicker];
    }
    [self tryAutoReturn]; // the session ended: head back to the last computer (after a grace period)
}

- (void)ipdClientStats:(NSString *)stats {
    _statsText = stats.length ? stats : nil;
    [self showStats];
    _picker.statsLine = _statsText;
}

// The stream size is fixed for a session: a change starts it over with the same computer (the virtual
// display stays; only capture restarts).
- (void)setStreamMode:(IPDStreamMode)mode {
    [NSUserDefaults.standardUserDefaults setInteger:mode forKey:kStreamModeKey];
    _panel.streamMode = mode;
    if (_client.connected) {
        // the session and its sound go on, the host changes the stream's size (an older host: a new session,
        // and the picture is kept meanwhile)
        [self showChoice:mode == IPDStreamLowLatency ? NSLocalizedString(@"Mode: low latency", nil)
                      : mode == IPDStreamBalanced   ? NSLocalizedString(@"Mode: balance", nil)
                                                    : NSLocalizedString(@"Mode: full sharpness", nil)];
        _restartUntil = [NSDate dateWithTimeIntervalSinceNow:5];
    }
    [_client changeStreamMode:mode];
}

#pragma mark - disconnect timer

- (void)keepSleepMinutes:(int)minutes {
    if (!minutes) _sleepFrom = nil;
    _sleepMinutes = minutes;
    _picker.sleepMinutes = minutes;
}

- (void)setSleepMinutes:(int)minutes {
    _sleepMinutes = minutes;
    [_picker addEvent:minutes > 0 ? [NSString stringWithFormat:NSLocalizedString(@"Timer: %d min", nil), minutes] : NSLocalizedString(@"Timer: off", nil)];
    _sleepFrom = _client.connected ? [NSDate date] : nil; // without a session the period starts with the next one
    [self armSleepTimer];
}

// Looks where the timer stands and schedules the next look: the warning, a countdown tick, or the end.
- (void)armSleepTimer {
    [_sleepTimer invalidate];
    _sleepTimer = nil;
    int left = 0;
    IPDSleepPhase phase = _client.connected && _sleepFrom
        ? ipd_sleep_phase(_sleepMinutes, _sleepFrom.timeIntervalSinceReferenceDate, NSDate.timeIntervalSinceReferenceDate, &left)
        : IPD_SLEEP_OFF;
    if (phase == IPD_SLEEP_WARNING && _dark) {
        // the computer sleeps and the iPad is dark: it locks by itself after its auto-lock time
        _sleepFrom = [NSDate date];
        phase = ipd_sleep_phase(_sleepMinutes, _sleepFrom.timeIntervalSinceReferenceDate, NSDate.timeIntervalSinceReferenceDate, &left);
    }
    if (phase != IPD_SLEEP_WARNING) [self dismissSleepAlert];
    BOOL tick = (phase == IPD_SLEEP_WAITING || phase == IPD_SLEEP_WARNING) && !_statsHidden;
    if (tick != (_cornerTick != nil)) {
        [_cornerTick invalidate];
        _cornerTick = nil;
        __weak IPDViewController *weakSelf = self;
        if (tick) _cornerTick = ipdTimer(1, YES, ^{ [weakSelf showCorner]; });
    }
    [self showCorner];
    if (phase == IPD_SLEEP_OFF) return;
    if (phase == IPD_SLEEP_EXPIRED) { [self sleepTimerDisconnect]; return; }
    if (phase == IPD_SLEEP_WARNING) [self showSleepAlert:left];
    __weak IPDViewController *weakSelf = self;
    _sleepTimer = ipdTimer(phase == IPD_SLEEP_WARNING
        ? ipd_sleep_tick(_sleepMinutes, _sleepFrom.timeIntervalSinceReferenceDate, NSDate.timeIntervalSinceReferenceDate)
        : left - IPD_SLEEP_WARN_S, NO, ^{ [weakSelf armSleepTimer]; });
    if (phase == IPD_SLEEP_WAITING) _sleepTimer.tolerance = 1; // lets iOS group the wake-up with others
}

- (NSString *)sleepAlertText:(int)left {
    return [NSString stringWithFormat:NSLocalizedString(@"The broadcast will be disconnected in %d s.", nil), left];
}

- (void)showSleepAlert:(int)left {
    if (_sleepAlert) { _sleepAlert.message = [self sleepAlertText:left]; return; }
    IPDAlert *a = [IPDAlert alertWithTitle:NSLocalizedString(@"Disconnect timer", nil) message:[self sleepAlertText:left]];
    a.yields = YES; // a question with someone waiting for the answer goes first; the countdown runs on
    __weak IPDViewController *weakSelf = self;
    [a addButton:NSLocalizedString(@"Disconnect now", nil) kind:IPDAlertDanger action:^{
        IPDViewController *s = weakSelf;
        if (!s) return;
        s->_sleepAlert = nil;
        [s->_client log:@"disconnect timer: ended by the user"];
        [s sleepTimerDisconnect];
    }];
    [a addButton:NSLocalizedString(@"Continue", nil) kind:IPDAlertMain action:^{
        IPDViewController *s = weakSelf;
        if (!s) return;
        s->_sleepAlert = nil;
        s->_sleepFrom = [NSDate date];
        [s->_client log:@"disconnect timer: continued"];
        [s armSleepTimer];
    }];
    _sleepAlert = a;
    [_client log:@"disconnect timer: asking whether to go on"];
    [self ask:a];
}

- (void)dismissSleepAlert {
    [_sleepAlert close];
    _sleepAlert = nil;
}

// Ends the session like "Disconnect" (the cable does not bring it back), so the iPad can lock.
- (void)sleepTimerDisconnect {
    [_sleepTimer invalidate];
    _sleepTimer = nil;
    [self dismissSleepAlert];
    _sleepFrom = nil;
    [_client log:@"disconnect timer: session ended so the iPad can lock"];
    [self disconnect];
}

- (void)setStatsShown:(BOOL)shown {
    _statsHidden = !shown;
    [_picker addEvent:shown ? NSLocalizedString(@"Indicators on", nil) : NSLocalizedString(@"Indicators off", nil)];
    _panel.statsShown = shown;
    _picker.statsShown = shown;
    [NSUserDefaults.standardUserDefaults setBool:_statsHidden forKey:kStatsHiddenKey];
    _stats.hidden = _statsHidden;
    _corner.hidden = _statsHidden;
    [self armSleepTimer];
}

// Top left the host's line; top right the disconnect timer (when set) and the battery: a bolt while the
// iPad charges, otherwise its level. Text only, with a shadow to read over the picture.
- (NSDictionary *)overlayAttributes {
    NSShadow *sh = [NSShadow new];
    sh.shadowColor = [UIColor colorWithWhite:0 alpha:0.9];
    sh.shadowOffset = CGSizeMake(0, 1);
    sh.shadowBlurRadius = 2;
    return @{NSFontAttributeName: _stats.font, NSForegroundColorAttributeName: _stats.textColor, NSShadowAttributeName: sh};
}

- (NSAttributedString *)overlayIcon:(void (^)(CGContextRef c, CGFloat w, CGFloat h))draw w:(CGFloat)w h:(CGFloat)h {
    UIGraphicsBeginImageContextWithOptions(CGSizeMake(w, h), NO, 0);
    draw(UIGraphicsGetCurrentContext(), w, h);
    UIImage *img = UIGraphicsGetImageFromCurrentImageContext();
    UIGraphicsEndImageContext();
    NSTextAttachment *att = [NSTextAttachment new];
    att.image = img;
    att.bounds = CGRectMake(0, (_stats.font.capHeight - h) / 2, w, h); // centred on the digits
    return [NSAttributedString attributedStringWithAttachment:att];
}

- (void)setOverlayItems:(IPDOverlayItems)items {
    _overlayItems = items;
    [NSUserDefaults.standardUserDefaults setInteger:(NSInteger)items forKey:kOverlayItemsKey];
    [self showStats];
}

// Both corners in one line, for the menu's page about them.
- (NSAttributedString *)overlayPreview {
    NSMutableAttributedString *s = [[NSMutableAttributedString alloc] initWithAttributedString:_stats.attributedText ?: [NSAttributedString new]];
    if (s.length && _corner.attributedText.length) [s appendAttributedString:[[NSAttributedString alloc] initWithString:@"   " attributes:[self overlayAttributes]]];
    if (_corner.attributedText.length) [s appendAttributedString:_corner.attributedText];
    return s.length ? s : [[NSAttributedString alloc] initWithString:NSLocalizedString(@"All indicators are hidden", nil) attributes:[self overlayAttributes]];
}

- (void)showStats {
    NSDictionary *a = [self overlayAttributes];
    NSString *line = _statsText ? [IPDHostPicker overlayLine:_statsText items:_overlayItems] : nil;
    _stats.attributedText = line ? [[NSAttributedString alloc] initWithString:line attributes:a] : nil;
    [self showCorner];
}

// Whether the cable really charges the iPad: a port too weak for it is not charging, as in the status bar.
// What the system says goes to the host log when it changes.
- (BOOL)charges {
    UIDevice *d = UIDevice.currentDevice;
    UIDeviceBatteryState st = d.batteryState;
    BOOL plugged = st == UIDeviceBatteryStateCharging || st == UIDeviceBatteryStateFull;
    double now = CACurrentMediaTime();
    if (!_capableAt || now - _capableAt >= 5 || plugged != _power.plugged) {
        _capableAt = now;
        char raw[96];
        _chargeCapable = ipd_power_capable(raw, sizeof raw);
        NSString *line = [NSString stringWithFormat:@"power: iOS state %d (1 battery, 2 charging, 3 full), driver: %s", (int)st, raw];
        if (_client.connected && ![line isEqualToString:_powerLogged]) {
            _powerLogged = line;
            [_client log:line];
        }
    }
    return ipd_power_charges(&_power, (IPDPowerNow){plugged, st == UIDeviceBatteryStateCharging, _chargeCapable, d.batteryLevel});
}

- (void)showCorner {
    if (!_statsText) {
        _corner.attributedText = nil;
        [self.view setNeedsLayout];
        return;
    }
    NSDictionary *a = [self overlayAttributes];
    CGColorRef color = _stats.textColor.CGColor;
    NSMutableAttributedString *s = [NSMutableAttributedString new];
    // until the end of the session
    int left = 0;
    IPDSleepPhase phase = _sleepFrom ? ipd_sleep_phase(_sleepMinutes, _sleepFrom.timeIntervalSinceReferenceDate, NSDate.timeIntervalSinceReferenceDate, &left) : IPD_SLEEP_OFF;
    if ((_overlayItems & IPDOverlayTimer) && (phase == IPD_SLEEP_WAITING || phase == IPD_SLEEP_WARNING)) {
        char t[16];
        ipd_sleep_format(left, t, sizeof t);
        [s appendAttributedString:[self overlayIcon:^(CGContextRef c, CGFloat w, CGFloat h) { ipd_icon_timer(c, w, color); } w:12 h:12]];
        [s appendAttributedString:[[NSAttributedString alloc] initWithString:[NSString stringWithFormat:@" %s   ", t] attributes:a]];
    }
    UIDevice *d = UIDevice.currentDevice;
    BOOL charging = [self charges];
    double level = d.batteryState == UIDeviceBatteryStateUnknown ? -1 : d.batteryLevel;
    if (_overlayItems & IPDOverlayBattery)
        [s appendAttributedString:[self overlayIcon:^(CGContextRef c, CGFloat w, CGFloat h) { ipd_icon_battery(c, w, h, color, level, charging); } w:22 h:11]];
    _corner.attributedText = s;
    [self.view setNeedsLayout];
}

- (void)touchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    if (_sleepFrom && !_sleepAlert) _sleepFrom = [NSDate date]; // someone is using the iPad: the period starts over
    // a tap outside the panel closes it (and goes no further: no click on the computer)
    if (_panel.shown && ![_panel pointInside:[touches.anyObject locationInView:_panel] withEvent:event]) {
        [_panel hide];
        return;
    }
    // a tap outside the open picker closes it while a session runs
    if (!_picker.hidden && _client.connected && ![_picker pointInside:[touches.anyObject locationInView:_picker] withEvent:event]) {
        _picker.hidden = YES;
        return;
    }
    if (!_picker.hidden) return;
    [_mouse touchesBegan:touches];
}
- (void)touchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event { [_mouse touchesMoved:touches]; }
- (void)touchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event { [_mouse touchesEnded:touches]; }
- (void)touchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event { [_mouse touchesCancelled:touches]; }
@end

@interface IPDAppDelegate : UIResponder <UIApplicationDelegate>
@property (nonatomic, strong) UIWindow *window;
@end

@implementation IPDAppDelegate
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)options {
    app.idleTimerDisabled = NO; // on only during a session (the computer list may let the iPad lock)
    NSLog(@"ipd: app launched");
    self.window = [[UIWindow alloc] initWithFrame:UIScreen.mainScreen.bounds];
    self.window.rootViewController = [IPDViewController new];
    [self.window makeKeyAndVisible];
    return YES;
}
@end

int main(int argc, char *argv[]) {
    @autoreleasepool {
        return UIApplicationMain(argc, argv, nil, NSStringFromClass([IPDAppDelegate class]));
    }
}
