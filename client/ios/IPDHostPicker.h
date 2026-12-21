// Panel listing computers found over Bonjour (_ipd-host._tcp): pick one to connect over Wi-Fi.
#import <UIKit/UIKit.h>
#import "IPDClient.h" // IPDStreamMode

@interface IPDHostPicker : UIView
@property (nonatomic, copy) void (^onConnect)(NSString *host, uint16_t port, NSString *name, BOOL byUser);
@property (nonatomic, copy) void (^onDisconnect)(void);
@property (nonatomic, copy) void (^onKeyboard)(void);   // the keyboard icon (top right, while connected)
@property (nonatomic, copy) void (^onStats)(BOOL shown); // the statistics icon (top right) was toggled
@property (nonatomic) BOOL statsShown;                  // the statistics icon is lit
@property (nonatomic, copy) void (^onStreamMode)(IPDStreamMode mode); // the speedometer icon (top right) was tapped
@property (nonatomic) IPDStreamMode streamMode;                       // where its needle stands
@property (nonatomic) BOOL connected;           // adds a "Disconnect" row and the keyboard icon
@property (nonatomic) int sleepMinutes;         // the disconnect timer row: 0 off, else minutes
@property (nonatomic) int panelSide;            // the floating panel's side row: IPD_SIDE_NEAREST or IPD_SIDE_*
@property (nonatomic, copy) void (^onPanelSide)(int side); // the row was tapped (next choice)
@property (nonatomic) float pointerSpeed;    // 0 slow, 1 fast
@property (nonatomic, copy) void (^onPointerSpeed)(float speed);
@property (nonatomic) int displayMode;          // the screen row: -1 none (no session, or the host cannot switch), 0 second display, 1 mirroring
@property (nonatomic, copy) void (^onDisplayMode)(int mode); // the row was tapped (the other mode)
@property (nonatomic, copy) void (^onSleepTimer)(int minutes); // the row was tapped (next choice)
@property (nonatomic, copy) NSString *connectedName; // the computer of the running session: marked "Connected"
@property (nonatomic, copy) NSString *message;  // status line under the title
@property (nonatomic, copy) NSString *autoConnectName; // connect to this computer as soon as it appears
// The app is in front: the panel browses whenever it is shown (set by the app on background / foreground).
@property (nonatomic) BOOL foreground;
- (void)startBrowsing;
// Connects (as automatic) to autoConnectName if that computer is already listed and resolved.
- (void)autoConnectIfVisible;
- (void)stopBrowsing;
@end
