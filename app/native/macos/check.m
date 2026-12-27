#import "Reader.h"

static NSURL *directory;

static void finish(const char *failure) {
    if (directory) [NSFileManager.defaultManager removeItemAtURL:directory error:NULL];
    fprintf(stderr, "AppKit reader: %s\n", failure ?: "PASS");
    exit(failure ? EXIT_FAILURE : EXIT_SUCCESS);
}

static void check(BOOL condition, const char *failure) {
    if (!condition) finish(failure);
}

static NSURL *fixture(NSString *name, NSString *source) {
    NSURL *url = [directory URLByAppendingPathComponent:name];
    check([source writeToURL:url atomically:NO encoding:NSUTF8StringEncoding error:NULL], "write fixture");
    return url;
}

static void checkView(NSTextView *text) {
    check(text.selectable && !text.editable, "read-only selection");
    check(text.usesFindBar && [text respondsToSelector:@selector(performTextFinderAction:)], "find bar");
    check([text.string hasPrefix:@"首篇 🧭\n正文 Bold\n下一段"], "rendered Markdown");
    NSFont *(^font)(NSString *) = ^NSFont *(NSString *part) {
        NSUInteger index = [text.string rangeOfString:part].location;
        return [text.textStorage attribute:NSFontAttributeName atIndex:index effectiveRange:NULL];
    };
    check(font(@"首篇").pointSize > font(@"正文").pointSize, "heading font");
    check(![font(@"Bold") isEqual:font(@"正文")], "strong font");

    NSString *expected = @"🧭\n正文 Bold\n下一段";
    text.selectedRange = [text.string rangeOfString:expected];
    NSPasteboard *board = [NSPasteboard pasteboardWithUniqueName];
    BOOL copied = [text writeSelectionToPasteboard:board types:text.writablePasteboardTypes]
        && [[board stringForType:NSPasteboardTypeString] isEqualToString:expected];
    [board releaseGlobally];
    check(copied, "cross-paragraph copy");
    [text scrollRangeToVisible:NSMakeRange(text.string.length - 1, 1)];
    check(NSMinY(text.visibleRect) > 0, "scroll to end");
}

@interface CheckReader : JMDReader
@property(nonatomic) NSUInteger errors;
@end

@implementation CheckReader
- (void)showError:(NSString *)message { self.errors++; }
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)app { return NO; }

// Each serial load submits its UI result before this marker reaches the main queue.
- (void)afterLoads:(dispatch_block_t)next {
    [self.loads addOperationWithBlock:^{ dispatch_async(dispatch_get_main_queue(), next); }];
}

- (void)applicationDidFinishLaunching:(NSNotification *)note {
    NSString *body = [@"" stringByPaddingToLength:1200 withString:@"用于滚动的正文。\n\n" startingAtIndex:0];
    NSString *source = [@"# 首篇 🧭\n\n正文 **Bold**\n\n下一段\n\n" stringByAppendingString:body];
    NSString *last = @"# 新文档\n\n最终正文\n";
    NSURL *first = fixture(@"第一篇.md", source);
    NSURL *second = fixture(@"另一篇.markdown", last);
    NSURL *html = fixture(@"跳过.html", @"<p>unsupported</p>");
    [self application:NSApp openURLs:@[html, first]];
    [self afterLoads:^{
        check(self.errors == 0 && [self.window.title isEqual:first.lastPathComponent], "first title");
        check([self.sourceText isEqual:source], "original source");
        checkView(self.text);
        [self openURL:html];
        [self afterLoads:^{
            check(self.errors == 1 && [self.window.title isEqual:first.lastPathComponent]
                  && [self.sourceText isEqual:source] && [self.text.string hasPrefix:@"首篇"], "reject HTML");
            [self openURL:first];
            [self openURL:second];
            [self afterLoads:^{
                check(self.errors == 1 && [self.window.title isEqual:second.lastPathComponent]
                      && [self.sourceText isEqual:last] && [self.text.string hasPrefix:@"新文档"], "latest open");
                check(self.text.selectedRange.location == 0 && NSMinY(self.text.visibleRect) < 1, "reset selection and scroll");
                [self openURL:first];
                [self.window close];
                [self afterLoads:^{
                    check(!self.window && !self.text && !self.sourceText.length, "release on close");
                    finish(NULL);
                }];
            }];
        }];
    }];
}
@end

int main(void) {
    @autoreleasepool {
        NSFileManager *files = NSFileManager.defaultManager;
        NSURL *dir = [files.temporaryDirectory URLByAppendingPathComponent:NSUUID.UUID.UUIDString isDirectory:YES];
        check([files createDirectoryAtURL:dir withIntermediateDirectories:NO attributes:nil error:NULL], "temp directory");
        directory = dir;
        [NSApplication sharedApplication];
        __attribute__((objc_precise_lifetime)) CheckReader *reader = [CheckReader new];
        NSApp.delegate = reader;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 15 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
            finish("timeout");
        });
        [NSApp run];
        finish("unexpected event loop exit");
    }
}
