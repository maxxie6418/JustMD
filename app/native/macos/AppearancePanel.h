#import "Style.h"

// The reader owns the settings. The floating view never writes defaults.
@interface JMDAppearancePanel : NSView
@property(nonatomic, copy) void (^onChange)(NSString *key, NSInteger value);
@property(nonatomic, copy) void (^onClose)(void);
- (void)updateStyle:(JMDStyle *)style defaults:(NSUserDefaults *)defaults;
- (void)focusCloseButton;
- (void)focusFontSize;
@end
