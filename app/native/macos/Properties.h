#import "Style.h"

// The same read-only metadata appears in one of these two locations.
// The reader owns placement, expansion per document and the source action.
@interface JMDStatus : NSButton
@property(nonatomic, copy) NSString *detail;
@property(nonatomic, copy) void (^onPlacement)(BOOL top);
@property(nonatomic, copy) void (^onSource)(void);
- (void)setCount:(NSUInteger)characters style:(JMDStyle *)style;
- (void)configure:(NSArray<NSDictionary *> *)fields atTop:(BOOL)top source:(BOOL)source;
- (BOOL)escape;
@end

@interface JMDProperties : NSView
@property(nonatomic) BOOL expanded;
@property(nonatomic, copy) void (^onEdit)(NSButton *);
@property(nonatomic, copy) void (^onToggle)(BOOL expanded);
@property(nonatomic, copy) void (^onPlacement)(BOOL top);
@property(nonatomic, copy) void (^onSource)(void);
- (void)updateStyle:(JMDStyle *)style fields:(NSArray<NSDictionary *> *)fields;
- (CGFloat)heightForWidth:(CGFloat)width;
@end
