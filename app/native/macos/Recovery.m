#import "Recovery.h"

NSString *JMDString(const uint8_t *bytes, size_t len) {
    // The Rust decoder has already removed a file BOM. A second U+FEFF
    // belongs to the user's text, even at the beginning of a callback.
    if (len >= 3 && bytes[0]==0xef && bytes[1]==0xbb && bytes[2]==0xbf) {
        NSUInteger start = 3;
        while (len-start >= 3 && bytes[start]==0xef && bytes[start+1]==0xbb && bytes[start+2]==0xbf) start+=3;
        NSString *prefix = [@"" stringByPaddingToLength:start/3 withString:@"\uFEFF" startingAtIndex:0];
        return [prefix stringByAppendingString:[[NSString alloc] initWithBytes:bytes+start length:len-start
            encoding:NSUTF8StringEncoding]];
    }
    return [[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding];
}


static dispatch_queue_t worker(void) {
    static dispatch_queue_t queue;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ queue = dispatch_queue_create("JustMD.recovery", DISPATCH_QUEUE_SERIAL); });
    return queue;
}
static NSURL *testDirectory;
static NSURL *directory(void) {
    if (testDirectory) return testDirectory;
    NSURL *app = [NSFileManager.defaultManager URLsForDirectory:NSApplicationSupportDirectory
        inDomains:NSUserDomainMask].firstObject;
    return [app URLByAppendingPathComponent:@"JustMD Native/Recovery" isDirectory:YES];
}
@interface JMDRecoveryOperation : NSObject
@property(nonatomic) NSString *error;
@property(nonatomic) NSMutableArray *entries;
@property(nonatomic) JMDRecoveryEntry *entry;
@end
@implementation JMDRecoveryOperation
@end
static void failed(void *ctx, const uint8_t *bytes, size_t length) {
    ((__bridge JMDRecoveryOperation *)ctx).error = JMDString(bytes,length);
}

@implementation JMDCheckpoint {
    JMDRecovery *_lease;
}
+ (void)setDirectoryForTesting:(NSURL *)url { testDirectory = url; }
+ (void)flush { dispatch_sync(worker(), ^{}); }
- (void)dealloc { jmd_recovery_release(_lease); }

- (BOOL)acquire:(NSString *)identifier operation:(JMDRecoveryOperation *)op {
    if (!_lease) _lease = jmd_recovery_claim(directory().fileSystemRepresentation,identifier.UTF8String,
        (__bridge void *)op,failed);
    return _lease != NULL;
}
- (JMDRecovery *)lease { return _lease; }

- (void)writeURL:(NSURL *)url original:(NSString *)original text:(NSString *)text
             bom:(BOOL)bom revision:(uint64_t)revision completion:(void (^)(NSString *))done {
    dispatch_async(worker(), ^{
        @autoreleasepool {
            JMDRecoveryOperation *op = [JMDRecoveryOperation new];
            NSData *base = [original dataUsingEncoding:NSUTF8StringEncoding];
            NSData *live = [text dataUsingEncoding:NSUTF8StringEncoding];
            BOOL ok = base && live && (!url || url.fileSystemRepresentation) &&
                [self acquire:nil operation:op] && jmd_recovery_put(self->_lease,url.fileSystemRepresentation,
                    (JMDBytes){base.bytes,base.length},(JMDBytes){live.bytes,live.length},bom,revision,
                    (__bridge void *)op,failed);
            dispatch_async(dispatch_get_main_queue(), ^{ done(ok ? nil : op.error ?: @"无法写入恢复副本"); });
        }
    });
}
- (void)clear:(void (^)(NSString *))done {
    dispatch_async(worker(), ^{
        JMDRecoveryOperation *op = [JMDRecoveryOperation new];
        BOOL ok = !self->_lease || jmd_recovery_clear(self->_lease,(__bridge void *)op,failed);
        if (ok && self->_lease) {
            jmd_recovery_release(self->_lease);
            self->_lease = NULL;
        }
        dispatch_async(dispatch_get_main_queue(), ^{ done(ok ? nil : op.error ?: @"无法清理恢复副本"); });
    });
}
@end

@implementation JMDRecoveryEntry
static NSURL *sourceURL(JMDBytes path) {
    return path.length ? [NSURL fileURLWithPath:JMDString(path.data,path.length)] : nil;
}
static void found(void *ctx, JMDBytes key, JMDBytes path) {
    JMDRecoveryEntry *entry = [JMDRecoveryEntry new];
    entry->_identifier = JMDString(key.data,key.length);
    entry->_url = sourceURL(path);
    [((__bridge JMDRecoveryOperation *)ctx).entries addObject:entry];
}
static void decoded(void *ctx, JMDBytes path, JMDBytes base, JMDBytes live, bool bom, uint64_t revision) {
    JMDRecoveryEntry *entry = ((__bridge JMDRecoveryOperation *)ctx).entry;
    entry->_url = sourceURL(path);
    entry->_original = JMDString(base.data,base.length);
    entry->_edited = JMDString(live.data,live.length);
    entry->_bom = bom;
    entry->_revision = revision;
}
+ (void)list:(void (^)(NSArray<JMDRecoveryEntry *> *, NSString *))done {
    dispatch_async(worker(), ^{
        @autoreleasepool {
            JMDRecoveryOperation *op = [JMDRecoveryOperation new];
            op.entries = [NSMutableArray array];
            BOOL ok = jmd_recovery_list(directory().fileSystemRepresentation,(__bridge void *)op,found,failed);
            dispatch_async(dispatch_get_main_queue(), ^{
                done(op.entries,op.error ?: (ok ? nil : @"无法读取恢复目录"));
            });
        }
    });
}
- (void)claim:(void (^)(JMDCheckpoint *, NSString *))done {
    dispatch_async(worker(), ^{
        @autoreleasepool {
            JMDRecoveryOperation *op = [JMDRecoveryOperation new];
            op.entry = self;
            JMDCheckpoint *lease = [JMDCheckpoint new];
            BOOL ok = [lease acquire:self.identifier operation:op] &&
                jmd_recovery_read(lease.lease,(__bridge void *)op,decoded,failed);
            dispatch_async(dispatch_get_main_queue(), ^{
                done(ok ? lease : nil,ok ? nil : op.error ?: @"恢复副本已被占用或无法读取。");
            });
        }
    });
}
- (NSString *)title {
    NSDate *date = [NSDate dateWithTimeIntervalSince1970:self.identifier.longLongValue/1000.0];
    NSString *time = [NSDateFormatter localizedStringFromDate:date dateStyle:NSDateFormatterShortStyle
        timeStyle:NSDateFormatterMediumStyle];
    return [NSString stringWithFormat:@"%@  ·  %@%@",self.url.lastPathComponent ?: @"未命名.md",time,
        self.url ? [@"  ·  " stringByAppendingString:self.url.URLByDeletingLastPathComponent.path.stringByAbbreviatingWithTildeInPath] : @""];
}
+ (void)choose:(NSArray<JMDRecoveryEntry *> *)entries inWindow:(NSWindow *)window
    completion:(void (^)(JMDRecoveryEntry *, BOOL))done {
    NSAlert *alert = [NSAlert new];
    alert.messageText = @"恢复未保存的文档";
    alert.informativeText = @"最近更新的副本排在前面。恢复后请核对内容并手动保存，原文件在此之前不会被改写。";
    NSPopUpButton *list = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(0,0,390,28) pullsDown:NO];
    for (JMDRecoveryEntry *entry in entries) {
        [list addItemWithTitle:[NSString stringWithFormat:@"%ld. %@",(long)list.numberOfItems+1,entry.title]];
    }
    [list selectItemAtIndex:0];
    alert.accessoryView = list;
    [alert addButtonWithTitle:@"恢复"];
    [alert addButtonWithTitle:@"稍后"].keyEquivalent = @"\e";
    [alert addButtonWithTitle:@"丢弃…"].hasDestructiveAction = YES;
    [alert beginSheetModalForWindow:window completionHandler:^(NSModalResponse response) {
        JMDRecoveryEntry *entry = entries[list.indexOfSelectedItem];
        if (response == NSAlertFirstButtonReturn) done(entry,NO);
        if (response != NSAlertThirdButtonReturn) return;
        NSAlert *confirm = [NSAlert new];
        confirm.messageText = @"丢弃这份恢复副本？";
        confirm.informativeText = [entry.title stringByAppendingString:@"\n此操作无法撤销，原文件不受影响。"];
        [confirm addButtonWithTitle:@"取消"].keyEquivalent = @"\e";
        [confirm addButtonWithTitle:@"丢弃"].hasDestructiveAction = YES;
        [confirm beginSheetModalForWindow:window completionHandler:^(NSModalResponse answer) {
            if (answer == NSAlertSecondButtonReturn) done(entry,YES);
        }];
    }];
}
@end
