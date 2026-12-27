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

static void checkNavigation(JMDReader *reader, NSString *source) {
    NSTextView *text = reader.text;
    NSTableView *outline = reader.outline;
    check(outline.enclosingScrollView.hidden && outline.numberOfRows == 3, "outline data");
    [reader toggleOutline:nil];
    check(!outline.enclosingScrollView.hidden && outline.visibleRect.size.width > 0, "outline width");
    [reader jumpToHeading:0];
    check(NSMinY(text.visibleRect) < 1, "first heading");
    NSRange bold = [text.string rangeOfString:@"Bold"];
    text.selectedRange = bold;
    NSSegmentedControl *mode = nil;
    for (NSToolbarItem *item in reader.window.toolbar.items) {
        if ([item.view isKindOfClass:NSSegmentedControl.class]) mode = (NSSegmentedControl *)item.view;
    }
    check(mode && mode.selectedSegment == 0, "read mode in toolbar");
    mode.selectedSegment = 1;
    [mode sendAction:mode.action to:mode.target];
    check(reader.showingSource && !text.editable && [text.string isEqual:source], "verbatim CRLF source");
    check(NSEqualRanges(text.selectedRange, [source rangeOfString:@"Bold"]), "selection excludes markup");
    [reader jumpToHeading:2];
    check(text.selectedRange.location == [source rangeOfString:@"## 重复标题" options:NSBackwardsSearch].location,
          "second duplicate heading in source");
    text.selectedRange = [source rangeOfString:@"Bold"];
    [reader toggleSource:nil];
    check(!reader.showingSource && mode.selectedSegment == 0
          && NSEqualRanges(text.selectedRange, bold), "round-trip selection");
    [outline selectRowIndexes:[NSIndexSet indexSetWithIndex:2] byExtendingSelection:NO];
    [outline sendAction:outline.action to:outline.target];
    check(text.selectedRange.location == [text.string rangeOfString:@"重复标题" options:NSBackwardsSearch].location
          && NSMinY(text.visibleRect) > 0, "second duplicate heading in reader");
}

static void checkWindows(NSURL *html, NSURL *first, NSURL *second) {
    JMDApplication *app = [JMDApplication new];
    NSApp.delegate = app;
    __block BOOL closingLast = NO;
    [NSNotificationCenter.defaultCenter addObserverForName:NSApplicationWillTerminateNotification
        object:NSApp queue:nil usingBlock:^(NSNotification *note) {
            check(closingLast && !app.readers.count, "terminate after last window");
            finish(NULL);
        }];
    [app application:NSApp openURLs:@[html, first, first, second]];
    check(app.readers.count == 2, "coalesce pending Finder requests and skip HTML");
    dispatch_group_t done = dispatch_group_create();
    for (JMDReader *reader in app.readers) {
        dispatch_group_enter(done);
        [reader.loads addOperationWithBlock:^{
            dispatch_async(dispatch_get_main_queue(), ^{ dispatch_group_leave(done); });
        }];
    }
    dispatch_group_notify(done, dispatch_get_main_queue(), ^{
        JMDReader *a = app.readers.firstObject, *b = app.readers.lastObject;
        check([a.window.representedURL isEqual:first] && [b.window.representedURL isEqual:second],
              "independent documents");
        [app application:NSApp openURLs:@[first]];
        check(app.readers.count == 2 && !a.pendingURL, "coalesce already open Finder request");
        [a toggleSource:nil];
        check(a.showingSource && !b.showingSource, "independent view modes");
        [a.window close];
        check(app.readers.count == 1 && app.readers.firstObject == b
              && [b.text.string hasPrefix:@"新文档"], "close one window");
        closingLast = YES;
        [b.window close];
    });
}

@interface CheckReader : JMDReader <NSApplicationDelegate>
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
    NSString *body = [@"" stringByPaddingToLength:1200 withString:@"用于滚动的正文。\r\n\r\n" startingAtIndex:0];
    NSString *source = [NSString stringWithFormat:@"# 首篇 🧭\r\n\r\n正文 **Bold**\r\n\r\n下一段\r\n\r\n"
        @"## 重复标题\r\n\r\n%@## 重复标题\r\n\r\n%@", body, body];
    NSString *last = @"# 新文档\n\n最终正文\n";
    NSURL *first = fixture(@"第一篇.md", source);
    NSURL *second = fixture(@"另一篇.markdown", last);
    NSURL *html = fixture(@"跳过.html", @"<p>unsupported</p>");
    [self openURL:first];
    [self afterLoads:^{
        check(self.errors == 0 && [self.window.title isEqual:first.lastPathComponent], "first title");
        check([self.sourceText isEqual:source], "original source");
        checkView(self.text);
        checkNavigation(self, source);
        CGFloat anchor = NSMinY(self.text.visibleRect);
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
                [self afterLoads:^{
                    check(fabs(NSMinY(self.text.visibleRect) - anchor) < 50, "resume reading position");
                    [self openURL:second];
                    [self.window close];
                    [self afterLoads:^{
                        check(!self.window && !self.text && !self.sourceText.length, "release on close");
                        checkWindows(html, first, second);
                    }];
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
