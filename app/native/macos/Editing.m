#import "Editing.h"
#import "Core.h"

@implementation JMDSourceSession {
    NSString *_baseline;
}
- (instancetype)initWithOriginal:(NSString *)original {
    if ((self = [super init])) {
        _undo = [NSUndoManager new];
        _text = original.copy;
        [self saved:_text live:_text];
    }
    return self;
}
- (void)changed:(NSString *)live {
    _needsPreview = YES;
    _dirty = ![live isEqualToString:_baseline];
}
- (void)saved:(NSString *)snapshot live:(NSString *)live {
    _baseline = snapshot.copy;
    _dirty = ![live isEqualToString:_baseline];
    NSRange first = [snapshot rangeOfCharacterFromSet:[NSCharacterSet characterSetWithCharactersInString:@"\r\n"]];
    _lineBreak = @"\n";
    if (first.location != NSNotFound && [snapshot characterAtIndex:first.location]=='\r') {
        _lineBreak = NSMaxRange(first)<snapshot.length && [snapshot characterAtIndex:NSMaxRange(first)]=='\n'
            ? @"\r\n" : @"\r";
    }
}
@end

static void writeError(void *ctx, const uint8_t *bytes, size_t length) {
    [(__bridge NSMutableString *)ctx appendString:[[NSString alloc] initWithBytes:bytes length:length
        encoding:NSUTF8StringEncoding]];
}

void JMDWriteSource(NSOperationQueue *worker, NSURL *url, NSString *snapshot,
                    BOOL bom, uint64_t expected, NSURL *copy, JMDWriteCompletion completion) {
    [worker addOperationWithBlock:^{
        @autoreleasepool {
            NSMutableString *error = [NSMutableString new];
            NSData *text = [snapshot dataUsingEncoding:NSUTF8StringEncoding];
            uint64_t revision = 0;
            if (!text || !url.fileSystemRepresentation || (copy && !copy.fileSystemRepresentation)) {
                [error appendString:@"无法编码文件路径或源码。"];
            } else {
                revision = jmd_save_source(url.fileSystemRepresentation,
                    (JMDBytes){text.bytes,text.length},bom,expected,copy.fileSystemRepresentation,
                    (__bridge void *)error,writeError);
            }
            dispatch_async(dispatch_get_main_queue(), ^{ completion(revision,error.length ? error.copy : nil); });
        }
    }];
}
