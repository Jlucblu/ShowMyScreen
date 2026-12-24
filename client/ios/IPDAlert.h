// A question over everything, looking like the menu (in place of UIAlertController). Its own layer rather than a
// presented view controller: questions queue up, one on screen at a time, and closing one leaves the others alone.
#import <UIKit/UIKit.h>

typedef NS_ENUM(NSInteger, IPDAlertKind) { IPDAlertPlain, IPDAlertMain, IPDAlertDanger };

@interface IPDAlert : UIView
+ (instancetype)alertWithTitle:(NSString *)title message:(NSString *)message;
+ (IPDAlert *)shown;                            // the question on screen now
+ (BOOL)asking;                                 // a question that does not yield is on screen
+ (void)setOnAsking:(void (^)(BOOL asking))block; // called before one comes up and after the last one has gone (a dark screen)
@property (nonatomic, copy) NSString *message;  // may change while shown (a countdown)
@property (nonatomic, copy) NSString *problem;  // a red line above the message
@property (nonatomic) BOOL yields;              // gives way to any other question, and comes back after it
// Calls the action right at the tap, then closes the question. Closed from elsewhere, it calls none.
- (void)addButton:(NSString *)title kind:(IPDAlertKind)kind action:(void (^)(void))action;
- (void)askCode;                                // a field for a pairing code; the main button (and Return) works once it is complete
@property (nonatomic, readonly) NSString *typed;
@property (nonatomic, copy) BOOL (^check)(void); // the main button: NO keeps the question open
- (void)askAgain:(NSString *)problem;           // empties the code field and says why
- (void)askIn:(UIView *)over;                   // now, or after the questions before it
- (void)close;                                  // on screen or still waiting; a tap after this counts for nothing
@end
