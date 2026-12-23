// The floating panel (ui-sketches/002, 004): a dark capsule of icon buttons at one side of the screen,
// opened by a three-finger hold, closed by a tap outside it. Geometry: IPDPanel.c.
#import <UIKit/UIKit.h>
#import "IPDClient.h" // IPDStreamMode

@interface IPDFloatingPanel : UIView
@property (nonatomic, copy) void (^onMenu)(void);
@property (nonatomic, copy) void (^onKeyboard)(void);
@property (nonatomic, copy) void (^onStreamMode)(void); // the speedometer: the next mode
@property (nonatomic, copy) void (^onRate)(void);       // the bitrate cap: the next step
@property (nonatomic, copy) void (^onStats)(void);      // the chart: statistics on / off
@property (nonatomic, copy) void (^onTrackpad)(void);   // the trackpad: on / off
@property (nonatomic, copy) void (^onLock)(void);       // the padlock: view only on / off
@property (nonatomic, copy) void (^onDisconnect)(void);
// A hold on a button opens its page of the menu: the gear the computers, the trackpad the control tab, the
// speedometer the modes, the chart the diagnostics (IPDMenuPage).
@property (nonatomic, copy) void (^onHold)(NSInteger page);
@property (nonatomic) IPDStreamMode streamMode;          // where the needle stands
// The bitrate cap and the steps of this link, Mbit/s; 0: the host has no such setting, no button.
- (void)setRate:(int)mbit steps:(NSArray<NSNumber *> *)steps autoBars:(int)autoBars; // 0: not automatic (ipd_icon_rate)
@property (nonatomic) BOOL statsShown;                   // the chart is lit
@property (nonatomic) BOOL trackpad;                     // the trackpad is lit
@property (nonatomic) BOOL locked;                       // view only: the padlock shut and lit, keyboard and trackpad dimmed
@property (nonatomic, readonly) BOOL shown;
// Shows the panel at a side (IPD_SIDE_*) of its superview: fades in, growing from 93 %.
- (void)showAtSide:(int)side;
- (void)hide;
@end
