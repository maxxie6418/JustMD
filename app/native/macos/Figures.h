#import "Core.h"
#import "Style.h"

typedef NS_ENUM(uint8_t, JMDFigureKind) { JMDInline, JMDDisplay, JMDMermaid };

@interface JMDFigure : NSObject
@property(nonatomic) NSRange range;
@property(nonatomic) JMDFigureKind kind;
@property(nonatomic, copy) NSString *source;
- (instancetype)initWithSize:(NSSize)size baseline:(CGFloat)baseline items:(const JMDDraw *)items count:(size_t)count;
- (void)applyTo:(NSMutableAttributedString *)body style:(JMDStyle *)style width:(CGFloat)width;
- (NSView *)previewWithStyle:(JMDStyle *)style limit:(NSSize)limit;
@end
