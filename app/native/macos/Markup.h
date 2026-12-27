#import "Core.h"
#import "Style.h"
#import "Tables.h"

@interface JMDCodeBlock : NSObject
@property(nonatomic) NSRange range;
@property(nonatomic, copy) NSString *language, *source;
@property(nonatomic) NSTimeInterval copiedUntil;
@end

@interface JMDMarkup : NSObject
@property(nonatomic, readonly) NSArray<JMDTable *> *tables;
@property(nonatomic, readonly) NSArray<JMDCodeBlock *> *blocks;
@property(nonatomic, readonly) JMDStyle *style;
@property(nonatomic, copy) void (^imageReady)(NSRange range);
- (instancetype)initWithLoad:(const JMDLoad *)load;
- (void)styleBody:(NSMutableAttributedString *)body style:(JMDStyle *)style width:(CGFloat)width;
- (void)loadImagesNear:(NSUInteger)location;
- (void)refreshPicture:(NSRange)range body:(NSMutableAttributedString *)body width:(CGFloat)width;
- (void)resizeImages:(NSMutableAttributedString *)body width:(CGFloat)width view:(NSTextStorage *)storage;
- (NSString *)plainText:(NSString *)text range:(NSRange)range;
- (JMDCodeBlock *)blockAt:(NSUInteger)position;
- (NSString *)linkAt:(NSUInteger)position;
- (BOOL)showImageAt:(NSUInteger)position inView:(NSTextView *)view;
@end

@interface JMDTextView (Blocks)
- (void)drawCodeInRect:(NSRect)rect;
- (BOOL)copyCodeAt:(NSUInteger)position to:(NSPasteboard *)board;
- (NSRect)copyRectFor:(JMDCodeBlock *)block;
@end
