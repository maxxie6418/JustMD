#import "Chrome.h"
#import "OutlineRail.h"
#import "Workspace.h"

// Each window owns an independent Rust reader and serial loading queue.
@interface JMDReader : NSObject <NSWindowDelegate,NSTextViewDelegate>
@property(nonatomic, readonly) JMDWindow *window;
@property(nonatomic, readonly) JMDTextView *text;
@property(nonatomic, readonly) JMDHeader *header;
@property(nonatomic, readonly) JMDStatus *status;
@property(nonatomic, readonly) JMDOutlineRail *outline;
@property(nonatomic, readonly) JMDWorkspace *workspace;
@property(nonatomic, readonly) NSOperationQueue *loads;
@property(nonatomic, readonly) NSURL *pendingURL;
@property(nonatomic, readonly) BOOL showingSource, focused;
@property(nonatomic, readonly) JMDStyle *style;
@property(nonatomic, readonly) NSUserDefaults *defaults;
@property(nonatomic, copy) void (^didClose)(JMDReader *);
- (instancetype)initWithDefaults:(NSUserDefaults *)defaults;
- (void)openURL:(NSURL *)url;
- (void)openRelated:(NSURL *)url;
- (void)showError:(NSString *)message;
- (NSString *)sourceText;
- (void)copySource:(id)sender;
- (void)copyCode:(id)sender;
- (void)toggleSource:(id)sender;
- (void)toggleOutline:(id)sender;
- (void)toggleTree:(id)sender;
- (void)chooseFolder:(id)sender;
- (void)toggleFocus:(id)sender;
- (void)jumpToHeading:(NSInteger)index;
- (void)find:(id)sender;
- (void)setPreference:(NSString *)key value:(NSInteger)value;
@end

@interface JMDReader (Menus)
- (void)performCommand:(NSButton *)sender;
- (NSMenu *)menuForCommand:(JMDCommand)command;
- (void)adjustSize:(NSMenuItem *)item;
@end

@interface JMDApplication : NSObject <NSApplicationDelegate>
@property(nonatomic, readonly) NSArray<JMDReader *> *readers;
- (void)open:(NSURL *)url replacing:(JMDReader *)target;
- (void)choose:(id)sender;
- (void)openInNewWindow:(id)sender;
- (void)copySource:(id)sender;
- (void)toggleSource:(id)sender;
- (void)toggleOutline:(id)sender;
- (void)toggleTree:(id)sender;
- (void)chooseFolder:(id)sender;
- (void)toggleFocus:(id)sender;
- (void)adjustSize:(id)sender;
@end
