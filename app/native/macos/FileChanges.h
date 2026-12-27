#import "Style.h"

// A watch tracks one document's disk baseline. Only the visible tab keeps
// descriptors open. Resuming a tab also checks for changes while inactive.
@interface JMDFileWatch : NSObject
@property(nonatomic, readonly) uint64_t revision;
@property(nonatomic, readonly) BOOL changed;
@property(nonatomic, readonly) NSString *error;
@property(nonatomic, copy) void (^onChange)(void);
- (instancetype)initWithURL:(NSURL *)url;
- (void)start:(uint64_t)baseline;
- (void)check;
- (void)recheck;
- (void)recheckThen:(dispatch_block_t)completion;
- (void)resetBaseline:(uint64_t)revision;
- (void)ignore;
- (void)stop;
@end

@interface JMDUpdateNotice : NSView
@property(nonatomic) BOOL dirty;
@property(nonatomic, copy) void (^onDetails)(void);
@property(nonatomic, copy) void (^onIgnore)(void);
@property(nonatomic, copy) void (^onUpdate)(void);
- (void)updateStyle:(JMDStyle *)style error:(NSString *)error;
@end

@interface JMDComparison : NSObject
@property(nonatomic, readonly) NSWindow *sheet;
@property(nonatomic, readonly) BOOL stale, ready;
// Set the mode before showing the sheet. Decisions refer only to the
// revision returned with the displayed diff, never a newer watch event.
@property(nonatomic) BOOL dirty, conflict;
@property(nonatomic, readonly) uint64_t revision;
@property(nonatomic, copy) void (^onIgnore)(void);
@property(nonatomic, copy) void (^onUpdate)(void);
@property(nonatomic, copy) void (^onOverwrite)(void);
@property(nonatomic, copy) void (^onCopy)(void);
@property(nonatomic, copy) void (^onClose)(void);
- (void)showIn:(NSWindow *)window url:(NSURL *)url watch:(JMDFileWatch *)watch
        style:(JMDStyle *)style text:(NSString *)original source:(BOOL)source;
- (void)revisionChanged;
- (void)refresh;
- (void)close;
@end
