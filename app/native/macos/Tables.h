#import <Cocoa/Cocoa.h>
@class JMDStyle;
extern NSAttributedStringKey const JMDTableTag;
extern NSAttributedStringKey const JMDTableIcon;
extern NSAttributedStringKey const JMDInlineTable;
NSUInteger JMDTagIndex(NSString *text);
NSColor *JMDTagColor(NSUInteger index, BOOL dark, BOOL background);
NSString *JMDColumnIcon(NSUInteger kind);

// All cell ranges are in display UTF-16 units and include their separator.
@interface JMDTable : NSObject
@property(nonatomic, readonly) NSUInteger columns;
@property(nonatomic, readonly) BOOL enhanced;
@property(nonatomic, readonly) NSArray<NSValue *> *cells;
@property(nonatomic, readonly) NSArray<NSNumber *> *alignments, *kinds, *widths;
// Interior column boundaries as fractions of the current text width.
@property(nonatomic, readonly) NSArray<NSNumber *> *dividers;
- (instancetype)initWithColumns:(NSUInteger)columns;
- (void)addCell:(NSRange)range alignment:(NSUInteger)alignment kind:(NSUInteger)kind width:(NSUInteger)width;
- (void)applyTo:(NSMutableAttributedString *)body style:(JMDStyle *)style width:(CGFloat)width;
- (void)resizeIn:(NSMutableAttributedString *)body width:(CGFloat)width storage:(NSTextStorage *)storage;
// Call on the unmodified substring of the selection before removing attachments.
- (void)restoreTabs:(NSMutableString *)selection inRange:(NSRange)range;
@end
