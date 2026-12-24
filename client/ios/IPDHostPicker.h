// The menu (ui-sketches/010, layout 06): the broadcast, control and details of the running session in three tabs,
// pages under them, and the computers found over Bonjour (_ipd-host._tcp): pick one to connect over Wi-Fi.
// Without a session it is the page with the computers.
#import <UIKit/UIKit.h>
#import "IPDClient.h" // IPDStreamMode

// What the overlay shows (bits of overlayItems), in the order of the Indicators page.
typedef NS_OPTIONS(NSUInteger, IPDOverlayItems) {
    IPDOverlayFps = 1, IPDOverlayLatency = 2, IPDOverlaySize = 4, IPDOverlayBitrate = 8, IPDOverlayLink = 16,
    IPDOverlayBattery = 32, IPDOverlayTimer = 64,
    IPDOverlayP95 = 128, IPDOverlayEncode = 256, IPDOverlayRtt = 512, IPDOverlayDropped = 1024, IPDOverlayAll = 2047
};

// Pages a hold on the panel's buttons opens.
typedef NS_ENUM(NSInteger, IPDMenuPage) {
    IPDMenuHome, IPDMenuComputers, IPDMenuManual, IPDMenuTrusted, IPDMenuQuality, IPDMenuTimer, IPDMenuPosition,
    IPDMenuGestures, IPDMenuIndicators, IPDMenuDiagnostics, IPDMenuLog, IPDMenuAbout, IPDMenuLicenses,
    IPDMenuControls // the second tab
};

@interface IPDHostPicker : UIView
// The host's statistics line cut down to the chosen items; the line itself if it is of an unknown kind.
+ (NSString *)overlayLine:(NSString *)stats items:(IPDOverlayItems)items;

// The session
@property (nonatomic) BOOL connected;
@property (nonatomic, copy) NSString *connectedName;
@property (nonatomic) BOOL usb;                 // over the cable
@property (nonatomic, copy) NSString *hostAddress; // the session's over Wi-Fi, nil: as Bonjour lists it
@property (nonatomic) uint16_t hostPort;        // of a session by a typed address, else 0
@property (nonatomic, copy) NSString *statsLine; // the host's last one (once a second), nil without a session
@property (nonatomic, copy) NSString *message;  // status line on the computers page (or under the address typed in): "Connecting…"
- (void)fail:(NSString *)reason;                 // the message, in red: a connection that did not work out
@property (nonatomic, copy) void (^onConnect)(NSString *host, uint16_t port, NSString *name, BOOL byUser);
@property (nonatomic, copy) void (^onDisconnect)(void); // asks first
@property (nonatomic, copy) NSString *autoConnectName;  // connect to this computer as soon as it appears
@property (nonatomic) BOOL autoReturn;          // return to the last computer by itself
@property (nonatomic, copy) void (^onAutoReturn)(BOOL on);
@property (nonatomic, copy) void (^onForget)(NSString *key, NSString *name); // a trusted computer: asks first

// The broadcast
@property (nonatomic) IPDStreamMode streamMode;
@property (nonatomic, copy) void (^onStreamMode)(IPDStreamMode mode);
@property (nonatomic, copy) void (^onRate)(void); // the next step
// 0: the host has no such setting. automatic: 1 the cap follows the link; autoBars as in ipd_icon_rate.
- (void)setRate:(int)mbit steps:(NSArray<NSNumber *> *)steps autoBars:(int)autoBars;
@property (nonatomic) int audioMode;            // -1 the host has not said, 0 computer, 1 iPad
@property (nonatomic, copy) void (^onAudioMode)(void);
@property (nonatomic) int displayMode;          // -1 none (no session, or the host cannot switch), 0 second display, 1 mirroring
@property (nonatomic, copy) void (^onDisplayMode)(int mode);
@property (nonatomic) int sleepMinutes;         // the disconnect timer: 0 off
@property (nonatomic, copy) void (^onSleepTimer)(int minutes);

// Control
@property (nonatomic) BOOL trackpad, locked;    // locked: view only, set here or on the computer
@property (nonatomic, copy) void (^onTrackpad)(BOOL on);
@property (nonatomic, copy) void (^onLock)(void);
@property (nonatomic) float pointerSpeed;       // 0 slow, 1 fast
@property (nonatomic, copy) void (^onPointerSpeed)(float speed);
@property (nonatomic) int panelSide;            // IPD_SIDE_NEAREST or IPD_SIDE_*
@property (nonatomic, copy) void (^onPanelSide)(int side);

// Details
@property (nonatomic) BOOL statsShown;
@property (nonatomic, copy) void (^onStats)(BOOL shown);
@property (nonatomic) IPDOverlayItems overlayItems;
@property (nonatomic, copy) void (^onOverlayItems)(IPDOverlayItems items);
@property (nonatomic, copy) NSAttributedString *(^overlayPreview)(void);
- (void)addEvent:(NSString *)text;              // a line of the connection log (kept while the app runs)

- (void)openPage:(IPDMenuPage)page;
- (void)reloadPage;                             // the page shown, with new contents
// A computer is being picked (an address typed in, a pick being resolved): no automatic return meanwhile.
@property (nonatomic, readonly) BOOL choosing;
@property (nonatomic, readonly) BOOL resolving; // a computer is picked, its address being looked up
- (void)dropPick;                               // the user disconnected: that pick, and what is said about it, is off
@property (nonatomic, copy) void (^onChoosing)(void); // it changed
- (void)checkChoosing;                          // it also ends with time: tells if it has

// The app is in front: the menu browses whenever it is shown (set by the app on background / foreground).
@property (nonatomic) BOOL foreground;
- (void)startBrowsing;
// Connects (as automatic) to autoConnectName if that computer is already listed and resolved.
// NO: it is not listed, or not resolved yet (it connects once it is).
- (BOOL)autoConnectIfVisible;
- (void)stopBrowsing;
@end
