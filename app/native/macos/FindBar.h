#import "Style.h"

@interface JMDFindBar : NSView <NSTextFieldDelegate>
@property(nonatomic, weak) JMDTextView *reader;
@property(nonatomic, copy) void (^onVisibilityChange)(void);
@property(nonatomic, readonly) NSTextField *input;
@property(nonatomic, readonly) NSUInteger count, current;
@property(nonatomic, readonly) NSRange activeRange;
- (void)updateStyle:(JMDStyle *)style;
- (void)open;
- (void)refresh;
- (void)move:(NSInteger)direction;
- (void)dismiss;
- (void)highlight:(NSRange)visible;
@end
