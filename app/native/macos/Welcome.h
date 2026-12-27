#import "Style.h"

// The home view displays the paths supplied by its reader. It does no file I/O.
@interface JMDWelcome : NSView
@property(nonatomic, copy) dispatch_block_t onNew, onRecover;
@property(nonatomic) NSUInteger recoveryCount;
@property(nonatomic, copy) void (^onFile)(void);
@property(nonatomic, copy) void (^onFolder)(void);
@property(nonatomic, copy) void (^onRecent)(NSURL *);
- (void)updateStyle:(JMDStyle *)style paths:(NSArray<NSString *> *)paths showRecent:(BOOL)show;
- (BOOL)escape;
@end
