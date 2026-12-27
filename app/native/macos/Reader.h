#import <Cocoa/Cocoa.h>

// Each window owns an independent Rust reader and serial loading queue.
@interface JMDReader : NSObject <NSWindowDelegate, NSTableViewDelegate, NSTableViewDataSource, NSToolbarDelegate>
@property(nonatomic, readonly) NSWindow *window;
@property(nonatomic, readonly) NSTextView *text;
@property(nonatomic, readonly) NSTableView *outline;
@property(nonatomic, readonly) NSOperationQueue *loads;
@property(nonatomic, readonly) NSURL *pendingURL;
@property(nonatomic, readonly) BOOL showingSource;
@property(nonatomic, copy) void (^didClose)(JMDReader *);
- (void)openURL:(NSURL *)url;
- (void)showError:(NSString *)message;
- (NSString *)sourceText;
- (void)copySource:(id)sender;
- (void)toggleSource:(id)sender;
- (void)toggleOutline:(id)sender;
- (void)jumpToHeading:(NSInteger)index;
@end

@interface JMDApplication : NSObject <NSApplicationDelegate>
@property(nonatomic, readonly) NSArray<JMDReader *> *readers;
- (void)choose:(id)sender;
- (void)openInNewWindow:(id)sender;
- (void)copySource:(id)sender;
- (void)toggleSource:(id)sender;
- (void)toggleOutline:(id)sender;
@end
