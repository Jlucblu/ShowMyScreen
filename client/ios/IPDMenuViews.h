// The parts the menu (IPDHostPicker) is built of, after ui-sketches/010, layout 06: rows, the two cards of the
// capsule, the tab bar and the pointer speed slider.
#import <UIKit/UIKit.h>

UIColor *ipdRGB(uint32_t hex);
// An icon drawn by one of the IPDIcons functions, as a UIImage of s × s points.
UIImage *ipdIcon(CGFloat s, void (^draw)(CGContextRef c));
// The light under a finger: on, the colour at once; off, it fades to the other one.
void ipdPress(UIView *v, BOOL on, UIColor *lit, UIColor *rest);

#define IPD_BLUE 0x62b8ff
#define IPD_MENU_GREEN 0x4dd973

// The menu's scrolling page. A row lights up at once under the finger (a scroll view holds the touch back to see
// whether it scrolls, and a quick tap would show nothing); a drag that starts on a row or a card still scrolls.
@interface IPDMenuBody : UIScrollView
@end

// The menu's colour coming in from the top down: there is more under it. Touches go through.
@interface IPDMenuFade : UIView
@end

// The speedometer's icon, its needle turning over to a new position in 0.2 s, from wherever it stands.
@interface IPDSpeedDial : NSObject
- (instancetype)initWithSize:(CGFloat)size show:(void (^)(UIImage *image))show;
- (void)turnTo:(int)position animated:(BOOL)animated; // 0, 1, 2 as in ipd_icon_speed
@end

// A line of the menu: icon and title (and a small line under it) on the left; a value, a chevron, a switch or
// another control on the right. With an action it lights up under the finger.
@interface IPDMenuRow : UIControl
@property (nonatomic, readonly) UILabel *title, *sub, *value;
@property (nonatomic, strong) UIImage *icon;
@property (nonatomic) BOOL more;              // a chevron: opens a page
@property (nonatomic, strong) UIView *control; // instead of the value (a switch, a slider, a text field)
@property (nonatomic) CGFloat inset;          // left and right, pt
@property (nonatomic) BOOL line;              // a hairline on top
@property (nonatomic, copy) void (^action)(void);
@property (nonatomic, copy) void (^refresh)(IPDMenuRow *row); // puts the current values in
@end

// Half of the capsule: an icon and three lines of text.
@interface IPDMenuCard : UIControl
@property (nonatomic, readonly) UIImageView *icon;
@property (nonatomic, readonly) UILabel *title, *value, *sub;
@property (nonatomic, copy) void (^action)(void);
@end

// Three tabs in a dark capsule.
@interface IPDMenuTabs : UIView
- (instancetype)initWithTitles:(NSArray<NSString *> *)titles icons:(NSArray<void (^)(CGContextRef, CGFloat, CGColorRef)> *)icons;
@property (nonatomic) NSInteger selected;
@property (nonatomic, copy) void (^onSelect)(NSInteger i);
@end

// A 32 × 18 pt white thumb on a 4 pt line with a gap of 3 pt either side of it.
@interface IPDMenuSlider : UISlider
@end

// A field for digits of a known pattern: what is still to be typed shows as dim zeros, the separators come by themselves.
// A code stands in the middle and does not move while typed; an address ends at the right edge with what is still to come.
// Its delegate passes on textField:shouldChangeCharactersInRange:replacementString: to change:to: and returns NO.
typedef NS_ENUM(NSInteger, IPDMask) { IPDMaskAddress, IPDMaskCode };
@interface IPDMaskField : UITextField
- (instancetype)initWithFrame:(CGRect)f mask:(IPDMask)mask font:(UIFont *)font;
- (void)change:(NSRange)range to:(NSString *)s;
@property (nonatomic, readonly) BOOL complete; // a code: all six digits are there
@end
