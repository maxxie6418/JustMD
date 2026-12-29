#import "Chrome.h"
#import "Commands.h"
#import "FindBar.h"
#import "FileChanges.h"
#import "OutlineRail.h"
#import "Workspace.h"

// One serial loading queue per window, one Rust reader per open tab.
@interface JMDReader : NSObject <NSWindowDelegate,NSTextViewDelegate>
@property(nonatomic, readonly) JMDWindow *window;
@property(nonatomic, readonly) JMDTextView *text;
@property(nonatomic, readonly) JMDHeader *header;
@property(nonatomic, readonly) JMDFormatBar *formatBar;
@property(nonatomic, readonly) JMDStatus *status;
@property(nonatomic, readonly) JMDProperties *properties;
@property(nonatomic, readonly) JMDFindBar *findBar;
@property(nonatomic, readonly) JMDUpdateNotice *notice;
@property(nonatomic, readonly) JMDComparison *comparison;
@property(nonatomic, readonly) JMDOutlineRail *outline;
@property(nonatomic, readonly) JMDWorkspace *workspace;
@property(nonatomic, readonly) NSOperationQueue *loads;
@property(nonatomic, readonly) NSURL *pendingURL;
@property(nonatomic, readonly) BOOL showingSource, instant, focused;
@property(nonatomic, readonly) BOOL dirty, hasChanges, saving;
+ (void)reviewReaders:(NSArray<JMDReader *> *)readers keepingCurrent:(BOOL)keep completion:(void (^)(BOOL))done;
@property(nonatomic, readonly) BOOL home, multiple, appearanceOpen;
@property(nonatomic, readonly) NSArray<NSURL *> *tabURLs;
@property(nonatomic, readonly) NSUInteger currentIndex;
@property(nonatomic, readonly) JMDStyle *style;
@property(nonatomic, readonly) NSUserDefaults *defaults;
@property(nonatomic, copy) void (^didClose)(JMDReader *);
@property(nonatomic, readonly) NSUInteger recoveryCount;
@property(nonatomic, readonly) NSInteger autosaveMode;
- (void)clearApprovedDrafts;
- (void)rememberPosition;
- (void)clearPositions;
- (instancetype)initWithDefaults:(NSUserDefaults *)defaults;
- (void)openURL:(NSURL *)url;
- (void)openRelated:(NSURL *)url;
- (BOOL)activateURL:(NSURL *)url;
- (void)selectTab:(NSUInteger)index;
- (void)closeTab:(NSUInteger)index;
- (void)newDocument:(id)sender;
- (void)recoverDocuments:(id)sender;
- (void)showHome:(id)sender;
- (void)resumeDocument:(id)sender;
- (void)toggleAppearance:(id)sender;
- (void)showFontSize;
- (void)showError:(NSString *)message;
- (void)editingError:(NSString *)message;
- (NSString *)sourceText;
- (void)saveDocument:(id)sender;
- (void)saveDocumentAs:(id)sender;
- (void)insertImage:(NSURL *)url bitmap:(NSData *)bitmap;
- (void)exportDocument:(id)sender;
- (void)exportSnapshot:(NSString *)snapshot from:(NSURL *)source to:(NSURL *)target
            completion:(void (^)(NSString *error))completion;
- (void)copySource:(id)sender;
- (void)copyCode:(id)sender;
- (void)toggleSource:(id)sender;
- (void)toggleEditor:(id)sender;
- (void)editInstant:(id)sender;
- (void)viewTable:(NSUInteger)number;
- (void)editSource:(id)sender;
- (void)previewDocument:(id)sender;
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

@interface JMDReader (Images)
- (void)insertSavedImage:(NSURL *)url bitmap:(NSData *)bitmap current:(BOOL (^)(void))current;
@end

@interface JMDReader (Commands)
- (BOOL)canFormat;
- (void)formatMarkdown:(id)sender;
- (void)chooseToolbar:(id)sender;
@end

@interface JMDApplication : NSObject <NSApplicationDelegate>
@property(nonatomic, readonly) NSArray<JMDReader *> *readers;
- (instancetype)initWithDefaults:(NSUserDefaults *)defaults;
- (JMDReader *)newReader;
- (void)open:(NSURL *)url replacing:(JMDReader *)target;
- (void)choose:(id)sender;
- (void)openInNewWindow:(id)sender;
- (void)openFiles:(NSArray<NSURL *> *)files from:(JMDReader *)target;
- (void)newDocument:(id)sender;
- (void)recoverDocuments:(id)sender;
- (void)showHome:(id)sender;
- (void)closeCurrent:(id)sender;
- (void)cycleTabs:(id)sender;
- (void)find:(id)sender;
- (void)toggleAppearance:(id)sender;
- (void)saveDocument:(id)sender;
- (void)saveDocumentAs:(id)sender;
- (void)exportDocument:(id)sender;
- (void)copySource:(id)sender;
- (void)toggleSource:(id)sender;
- (void)toggleEditor:(id)sender;
- (void)editInstant:(id)sender;
- (void)editSource:(id)sender;
- (void)previewDocument:(id)sender;
- (void)formatMarkdown:(id)sender;
- (void)chooseToolbar:(id)sender;
- (void)toggleOutline:(id)sender;
- (void)toggleTree:(id)sender;
- (void)chooseFolder:(id)sender;
- (void)toggleFocus:(id)sender;
- (void)adjustSize:(id)sender;
@end
