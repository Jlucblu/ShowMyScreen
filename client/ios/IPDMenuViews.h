// The parts the menu (IPDHostPicker) is built of, after ui-sketches/010, layout 06: rows, the two cards of the
// capsule, the tab bar and the pointer speed slider.
#import <UIKit/UIKit.h>

UIColor *ipdRGB(uint32_t hex);
// An icon drawn by one of the IPDIcons functions, as a UIImage of s × s points.
UIImage *ipdIcon(CGFloat s, void (^draw)(CGContextRef c));

#define IPD_BLUE 0x62b8ff
#define IPD_MENU_GREEN 0x4dd973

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
