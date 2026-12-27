#import <Cocoa/Cocoa.h>
@class JMDStyle;

// All cell ranges are in display UTF-16 units and include their separator.
@interface JMDTable : NSObject
@property(nonatomic, readonly) NSUInteger columns;
@property(nonatomic, readonly) NSArray<NSValue *> *cells;
- (instancetype)initWithColumns:(NSUInteger)columns;
- (void)addCell:(NSRange)range alignment:(NSUInteger)alignment;
- (void)applyTo:(NSMutableAttributedString *)body style:(JMDStyle *)style;
// Call on the unmodified substring of the selection before removing attachments.
- (void)restoreTabs:(NSMutableString *)selection inRange:(NSRange)range;
@end
