#import "Style.h"

// The buffer and undo manager belong to the source session. This object
// only changes presentation, and is detached on leaving instant mode.
@interface JMDInstantLayout : NSObject
- (instancetype)initWithView:(JMDTextView *)view style:(JMDStyle *)style;
- (void)refresh;
- (void)textChanged;
- (void)selectionChanged;
- (BOOL)toggleSelectedTask;
- (BOOL)toggleTaskAtPoint:(NSPoint)point;
- (NSUInteger)generate:(NSLayoutManager *)layout glyphs:(const CGGlyph *)glyphs
            properties:(const NSGlyphProperty *)props indexes:(const NSUInteger *)indexes
                  font:(NSFont *)font range:(NSRange)range;
@end
