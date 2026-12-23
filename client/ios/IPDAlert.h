// A question over everything, looking like the menu (in place of UIAlertController): present it as any view controller.
#import <UIKit/UIKit.h>

typedef NS_ENUM(NSInteger, IPDAlertKind) { IPDAlertPlain, IPDAlertMain, IPDAlertDanger };

@interface IPDAlert : UIViewController
+ (instancetype)alertWithTitle:(NSString *)title message:(NSString *)message;
@property (nonatomic, copy) NSString *message;  // may change while shown (a countdown)
@property (nonatomic, copy) NSString *problem;  // a red line above the message
// Closes the question, then calls the action. Closed from elsewhere, it calls none.
- (void)addButton:(NSString *)title kind:(IPDAlertKind)kind action:(void (^)(void))action;
- (void)askCode;                                // a field for a pairing code; the main button (and Return) works once it is complete
@property (nonatomic, readonly) NSString *typed;
@end
