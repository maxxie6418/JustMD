#import <Cocoa/Cocoa.h>

// One sidebar per window. All callbacks run on the main thread.
@interface JMDWorkspace : NSView
@property(nonatomic, copy) void (^onOpen)(NSURL *url);
@property(nonatomic, copy) void (^onResize)(CGFloat width);
@property(nonatomic, copy) void (^onClose)(void);
@property(nonatomic, copy) void (^onReady)(void);
@property(nonatomic, copy) void (^onError)(NSString *message);
@property(nonatomic, readonly) NSURL *rootURL;
@property(nonatomic, copy) NSURL *currentURL;
@property(nonatomic, readonly) NSUInteger fileCount;
@property(nonatomic, readonly) NSOutlineView *tree;
@property(nonatomic, readonly) NSSearchField *search;
- (void)chooseFolder:(NSWindow *)window;
- (void)loadFolder:(NSURL *)url;
- (void)setForeground:(NSColor *)fg secondary:(NSColor *)secondary
               accent:(NSColor *)accent background:(NSColor *)background;
@end
