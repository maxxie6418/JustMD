#import <Cocoa/Cocoa.h>

@class JMDMarkup, JMDFindBar, JMDInstantLayout, JMDTableHover;
@interface JMDTextView : NSTextView <NSLayoutManagerDelegate>
@property(nonatomic, weak) JMDMarkup *markup;
@property(nonatomic) JMDInstantLayout *instantLayout;
@property(nonatomic, copy) NSString *sourceLineBreak;
@property(nonatomic, weak) JMDFindBar *documentFind;
@property(nonatomic) NSTextField *cellEditor;
@property(nonatomic) JMDTableHover *tableHover;
@property(nonatomic) NSOperationQueue *tableTasks;
@property(nonatomic, copy) void (^onInstant)(NSRange selection);
@property(nonatomic, copy) void (^onImage)(NSURL *url, NSData *bitmap);
@property(nonatomic, copy) void (^onFind)(NSMenuItem *sender);
- (BOOL)placeContinuationAtPoint:(NSPoint)point;
- (void)cancelContinuation;
- (NSUInteger)characterAtPoint:(NSPoint)point;
- (BOOL)applyReplacement:(NSString *)string range:(NSRange)range selection:(NSRange)selection;
@end

// A snapshot. A background load can finish while the window changes theme.
@interface JMDStyle : NSObject
@property(nonatomic, readonly) NSColor *background, *foreground, *secondary, *accent, *chrome, *separator, *desk;
@property(nonatomic, readonly) NSInteger theme, fontSize, family, paragraph, lineHeight;
@property(nonatomic, readonly) BOOL dark;
+ (NSArray<NSString *> *)names;
+ (NSImage *)swatch:(NSInteger)theme;
- (instancetype)initWithDefaults:(NSUserDefaults *)defaults;
- (instancetype)initForPrintWithDefaults:(NSUserDefaults *)defaults;
- (NSDictionary *)attributes:(uint32_t)flags;
- (NSDictionary *)sourceAttributes;
@end
