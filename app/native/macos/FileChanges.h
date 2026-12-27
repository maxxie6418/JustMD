#import "Style.h"

// A watch belongs to a single loaded version. Only the visible tab keeps
// descriptors open. Resuming a tab also checks for changes while inactive.
@interface JMDFileWatch : NSObject
@property(nonatomic, readonly) uint64_t revision;
@property(nonatomic, readonly) BOOL changed;
@property(nonatomic, readonly) NSString *error;
@property(nonatomic, copy) void (^onChange)(void);
- (instancetype)initWithURL:(NSURL *)url;
- (void)start:(uint64_t)baseline;
- (void)check;
- (void)ignore;
- (void)stop;
@end

@interface JMDUpdateNotice : NSView
@property(nonatomic, copy) void (^onDetails)(void);
@property(nonatomic, copy) void (^onIgnore)(void);
@property(nonatomic, copy) void (^onUpdate)(void);
- (void)updateStyle:(JMDStyle *)style error:(NSString *)error;
@end

@interface JMDComparison : NSObject
@property(nonatomic, readonly) NSWindow *sheet;
@property(nonatomic, readonly) BOOL stale, ready;
@property(nonatomic, copy) void (^onIgnore)(void);
@property(nonatomic, copy) void (^onUpdate)(void);
- (void)showIn:(NSWindow *)window url:(NSURL *)url watch:(JMDFileWatch *)watch
        style:(JMDStyle *)style text:(NSString *)original source:(BOOL)source;
- (void)revisionChanged;
- (void)refresh;
- (void)close;
@end
