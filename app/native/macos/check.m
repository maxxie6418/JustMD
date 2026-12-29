#import "Reader.h"
#import "Instant.h"
#import "Recovery.h"
#import "Markup.h"
#import "Welcome.h"
#import "AppearancePanel.h"

static NSURL *directory;
static NSString *suite;

static void finish(const char *failure) {
    [JMDCheckpoint flush];
    if (directory) [NSFileManager.defaultManager removeItemAtURL:directory error:NULL];
    if (suite) [NSUserDefaults.standardUserDefaults removePersistentDomainForName:suite];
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
    check(!text.usesFindBar && [(JMDTextView *)text onFind], "one document find interface");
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
    JMDOutlineRail *outline = reader.outline;
    CGFloat width = text.textContainer.containerSize.width;
    CGFloat y = NSMinY(text.visibleRect);
    check(outline.mode == 0 && !outline.expanded && outline.headingCount == 3, "outline data");
    [reader toggleOutline:nil];
    check(outline.expanded && outline.mode == 1 && NSWidth([outline rectForHeadingAtIndex:0]) > 0, "outline open");
    check(text.textContainer.containerSize.width == width && NSMinY(text.visibleRect) == y, "rail does not reflow");
    [reader toggleOutline:nil];
    [reader jumpToHeading:0];
    check(NSMinY(text.visibleRect) < 1, "first heading");
    NSRange bold = [text.string rangeOfString:@"Bold"];
    text.selectedRange = bold;
    NSButton *button = [reader.header button:JMDSource];
    [reader.window.contentView layoutSubtreeIfNeeded];
    check(!reader.showingSource && NSWidth(button.frame) > 0, "preview mode");
    NSView *frame = reader.window.contentView.superview;
    NSPoint center = [button convertPoint:NSMakePoint(NSMidX(button.bounds), NSMidY(button.bounds))
                                   toView:frame.superview];
    check([frame hitTest:center] == button, "titlebar controls accept clicks");
    [button sendAction:button.action to:button.target];
    check(reader.showingSource && text.editable && [text.string isEqual:source], "verbatim CRLF source");
    check(NSEqualRanges(text.selectedRange, [source rangeOfString:@"Bold"]), "selection excludes markup");
    [reader jumpToHeading:2];
    check(text.selectedRange.location == [source rangeOfString:@"## 重复标题" options:NSBackwardsSearch].location,
          "second duplicate heading in source");
    text.selectedRange = [source rangeOfString:@"Bold"];
    [reader toggleSource:nil];
    check(!reader.showingSource
          && NSEqualRanges(text.selectedRange, bold), "round-trip selection");
    [outline activateHeadingAtIndex:2];
    check(outline.expanded && outline.currentIndex == 2, "outline opens after jump");
    check(text.selectedRange.location == [text.string rangeOfString:@"重复标题" options:NSBackwardsSearch].location
          && NSMinY(text.visibleRect) > 0, "second duplicate heading in reader");
}

static void checkAppearance(JMDReader *reader) {
    check(reader.workspace.hidden && !reader.status.hidden && [reader.status.detail containsString:@"CRLF"],
          "initial workspace and format");
    check([reader.defaults stringArrayForKey:@"recent"].count > 0, "recent files");
    NSMenu *view = [reader menuForCommand:JMDView];
    NSMenu *palette = [view itemWithTitle:@"主题配色"].submenu;
    check(palette.numberOfItems == 11, "ten palettes and system");
    NSRange bold = [reader.text.string rangeOfString:@"Bold"];
    reader.text.selectedRange = bold;
    [palette performActionForItemAtIndex:4];
    check(reader.style.theme == 4 && !reader.style.dark && NSEqualRanges(reader.text.selectedRange,bold), "warm theme");
    [reader setPreference:@"fontSize" value:20];
    NSFont *font = [reader.text.textStorage attribute:NSFontAttributeName atIndex:bold.location effectiveRange:NULL];
    check(font.pointSize == 20 && NSEqualRanges(reader.text.selectedRange,bold), "font size and selection");
    [reader toggleSource:nil];
    [reader setPreference:@"palette" value:8];
    check(reader.style.dark && reader.showingSource, "dark in source");
    [reader toggleSource:nil];
    check(NSEqualRanges(reader.text.selectedRange,bold), "selection after restyle");
    [reader setPreference:@"width" value:600];
    check(reader.text.textContainer.containerSize.width <= 601, "narrow preset");
    [reader setPreference:@"paper" value:1];
    check([reader.window.backgroundColor isEqual:reader.style.desk], "paper mode");
    [reader toggleFocus:nil];
    check(reader.focused && reader.header.hidden && !reader.header.exitPill.hidden &&
          reader.status.hidden && reader.outline.mode == 2, "enter focus");
    [reader.window sendEvent:[NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:0
        timestamp:0 windowNumber:reader.window.windowNumber context:nil characters:@"\e" charactersIgnoringModifiers:@"\e"
        isARepeat:NO keyCode:53]];
    check(!reader.focused && !reader.header.hidden && reader.header.exitPill.hidden && !reader.status.hidden, "escape focus");
    [reader setPreference:@"fontSize" value:16];
    [reader setPreference:@"width" value:760];
    [reader setPreference:@"paper" value:0];
    [reader setPreference:@"palette" value:0];
}

static void until(BOOL (^ready)(void), dispatch_block_t next);

static void checkQuit(JMDReader *reader, NSURL *file, dispatch_block_t closing) {
    [reader openURL:file];
    [reader.loads addOperationWithBlock:^{
        dispatch_async(dispatch_get_main_queue(), ^{
            [reader toggleSource:nil];
            [reader.text insertText:@"退出前" replacementRange:NSMakeRange(reader.text.string.length,0)];
            check(reader.dirty, "quit fixture is dirty");
            // Termination can itself be triggered by a main-queue callback.
            // A nested wait here would starve both the sheet and the save.
            [NSApp terminate:nil];
            until(^BOOL{ return reader.window.attachedSheet != nil; }, ^{
                [reader.window endSheet:reader.window.attachedSheet returnCode:NSAlertSecondButtonReturn];
                dispatch_async(dispatch_get_main_queue(), ^{
                    check(reader.dirty && [reader.sourceText hasSuffix:@"退出前"], "cancel quit retains input");
                    [reader.window performClose:nil];
                    check(reader.window.attachedSheet != nil, "last window reviews changes");
                    closing();
                    [reader.window endSheet:reader.window.attachedSheet returnCode:NSAlertFirstButtonReturn];
                });
            });
        });
    }];
}

static void checkWindows(NSURL *html, NSURL *first, NSURL *second) {
    NSUserDefaults *defaults = [[NSUserDefaults alloc] initWithSuiteName:suite];
    JMDApplication *app = [[JMDApplication alloc] initWithDefaults:defaults];
    NSApp.delegate = app;
    __block BOOL closingLast = NO;
    [NSNotificationCenter.defaultCenter addObserverForName:NSApplicationWillTerminateNotification
        object:NSApp queue:nil usingBlock:^(NSNotification *note) {
            check(closingLast && !app.readers.count, "terminate after last window");
            check([[NSString stringWithContentsOfURL:second encoding:NSUTF8StringEncoding error:NULL]
                hasSuffix:@"退出前"], "save completes before termination");
            finish(NULL);
        }];
    [app applicationDidFinishLaunching:[NSNotification notificationWithName:NSApplicationDidFinishLaunchingNotification
                                                                    object:NSApp]];
    JMDReader *home = app.readers.firstObject;
    check(home.home && !home.pendingURL && !home.window.representedURL && home.status.hidden,
          "no-argument launch presents home without a file panel");
    [home.window.contentView layoutSubtreeIfNeeded];
    check([home.window.firstResponder isKindOfClass:JMDWelcome.class] &&
          [home.header button:JMDFind].hidden, "home focus and header");
    [home toggleAppearance:nil];
    check(home.appearanceOpen && !home.tabURLs.count, "appearance example is not an open file");
    [home.window setContentSize:NSMakeSize(410,520)];
    NSView *panel = nil, *sample = nil;
    for (NSView *view in home.window.contentView.subviews) {
        if ([view isKindOfClass:JMDAppearancePanel.class]) panel = view;
        if ([view isKindOfClass:NSScrollView.class] && !view.hidden) sample = view;
    }
    check(panel && sample && !NSIntersectsRect(panel.frame,sample.frame), "compact home example clears panel");
    check(home.window.onEscape() && !home.appearanceOpen, "escape from theme panel");
    [home.window setContentSize:NSMakeSize(1160,760)];
    home.window.onFiles(@[html,first,first,second]);
    check(app.readers.firstObject == home, "drop reuses home window");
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
        [b setPreference:@"multiTab" value:1];
        [b toggleSource:nil];
        NSRange selection = [b.text.string rangeOfString:@"最终正文"];
        b.text.selectedRange = selection;
        NSURL *snapshot = fixture(@"多标签.md", @"# 原有版本\n\n测试");
        b.window.onFiles(@[first,snapshot,first]);
        [b.loads addOperationWithBlock:^{
            dispatch_async(dispatch_get_main_queue(), ^{
                check(app.readers.count == 1 && b.tabURLs.count == 3 && b.currentIndex == 2,
                      "multi-file drop deduplicates tabs");
                fixture(@"多标签.md", @"# 另一个版本");
                [app application:NSApp openURLs:@[second]];
                check(b.currentIndex == 0 && b.showingSource && NSEqualRanges(b.text.selectedRange,selection),
                      "Finder switches back to source tab and its selection");
                [b selectTab:1];
                [b jumpToHeading:2];
                CGFloat y = NSMinY(b.text.visibleRect);
                check(y > 0, "scroll in tab");
                [b selectTab:2];
                check([b.text.string hasPrefix:@"原有版本"], "switching tabs preserves in-memory version");
                [b showHome:nil];
                [b setPreference:@"palette" value:8];
                [b resumeDocument:nil];
                check(!b.home && b.style.dark && b.tabURLs.count == 3, "home round trip");
                [b selectTab:1];
                check(fabs(NSMinY(b.text.visibleRect)-y) < 50 && !b.showingSource, "restore tab position");
                [b toggleAppearance:nil];
                check(b.appearanceOpen && b.text.textContainer.containerSize.width <= 710, "panel leaves article readable");
                [b toggleAppearance:nil];
                [b closeTab:1];
                check(b.currentIndex == 1 && [b.sourceText containsString:@"原有版本"], "close selects next tab");
                [b setPreference:@"multiTab" value:0];
                check(b.tabURLs.count == 1 && b.currentIndex == 0 && [b.tabURLs.firstObject isEqual:snapshot],
                      "single-document mode retains current tab");
                [b setPreference:@"multiTab" value:1];
                [app closeCurrent:nil];
                check(b.home && !b.tabURLs.count && !b.sourceText.length, "closing final tab returns home");
                checkQuit(b,second,^{ closingLast = YES; });
            });
        }];
    });
}

@interface JMDReader (SavePanelResult)
- (void)writeToCopy:(NSURL *)copy expected:(uint64_t)expected;
@end

@interface CheckReader : JMDReader <NSApplicationDelegate>
@property(nonatomic) NSUInteger errors;
@property(nonatomic) BOOL inspectingTable, hitURL;
@end

@implementation CheckReader
- (void)showError:(NSString *)message { self.errors++; }
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)app { return NO; }

// Each serial load submits its UI result before this marker reaches the main queue.
- (void)afterLoads:(dispatch_block_t)next {
    [self.loads addOperationWithBlock:^{ dispatch_async(dispatch_get_main_queue(), next); }];
}

- (BOOL)textView:(NSTextView *)view clickedOnLink:(id)link atIndex:(NSUInteger)position {
    if (!self.inspectingTable) return [super textView:view clickedOnLink:link atIndex:position];
    // Resolve the hit without launching a browser during the test.
    self.hitURL = [[self.text.markup linkAt:position] isEqual:@"https://typora.io"];
    return YES;
}

// Wait for observable state, including actual vnode delivery and the
// generation-filtered background search, without sleeping on the UI thread.
static void until(BOOL (^ready)(void), dispatch_block_t next) {
    if (ready()) { next(); return; }
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,25*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
        until(ready,next);
    });
}

// All writes in these window tests are confined to the temporary fixture
// directory. Observe both the editor and the exact bytes on disk.
static BOOL diskEquals(NSURL *url,NSString *expected) {
    return [[NSData dataWithContentsOfURL:url] isEqualToData:[expected dataUsingEncoding:NSUTF8StringEncoding]];
}
static NSString *diskText(NSURL *url) {
    return [[NSString alloc] initWithData:[NSData dataWithContentsOfURL:url] encoding:NSUTF8StringEncoding];
}
static void typeEnd(NSTextView *text, NSString *value) {
    [text insertText:value replacementRange:NSMakeRange(text.string.length,0)];
    [text breakUndoCoalescing];
}


// Use the same completion path as the system save panel, without asking
// the person running the tests to type into a Finder extension process.
static void revisionError(void *context, const uint8_t *bytes, size_t length) {
    finish("unable to read recovery test revision");
}
static NSUInteger recordCount(void) {
    NSURL *root = [directory URLByAppendingPathComponent:@"Recovery"];
    NSUInteger count = 0;
    for (NSURL *item in [NSFileManager.defaultManager enumeratorAtURL:root
            includingPropertiesForKeys:nil options:0 errorHandler:nil]) {
        if ([item.pathExtension isEqualToString:@"jmdr"]) count++;
    }
    return count;
}

- (void)checkDrafts:(dispatch_block_t)next {
    check(!self.autosaveMode && !self.hasChanges, "manual save by default");
    [self setPreference:@"multiTab" value:1];
    [self showHome:nil];
    NSArray *recent = [self.defaults stringArrayForKey:@"recent"];
    JMDWelcome *home = (JMDWelcome *)self.window.firstResponder;
    home.onNew();
    check(!self.home && self.showingSource && self.text.editable && !self.sourceText.length &&
          !self.window.representedURL && !self.workspace.currentURL && !self.dirty &&
          [recent isEqual:[self.defaults stringArrayForKey:@"recent"]], "new untitled inline");
    typeEnd(self.text,@"# 海边 🧭");
    until(^BOOL{ return recordCount() == 1; }, ^{
        [JMDRecoveryEntry list:^(NSArray *entries, NSString *error) {
            check(!error && !entries.count, "do not offer a live draft for recovery");
            [self.text.undoManager undo];
            until(^BOOL{ return !recordCount(); }, ^{
                check(!self.dirty, "undo to blank clears checkpoint");
                [self.text.undoManager redo];
                NSURL *existing = fixture(@"已有.md",@"原文件");
                [self writeToCopy:existing expected:0];
                until(^BOOL{ return self.window.attachedSheet != nil; }, ^{
                    check(self.dirty && !self.window.representedURL && diskEquals(existing,@"原文件"),
                          "first save refuses an existing destination");
                    [self.window endSheet:self.window.attachedSheet returnCode:NSAlertFirstButtonReturn];
                    dispatch_async(dispatch_get_main_queue(), ^{
                        NSURL *url = [directory URLByAppendingPathComponent:@"海边.md"];
                        [self writeToCopy:url expected:0];
                        typeEnd(self.text,@" 后续");
                        until(^BOOL{ return !self.saving; }, ^{
                            check([self.window.representedURL.path isEqual:url.path] && self.dirty &&
                                  diskEquals(url,@"# 海边 🧭") && [self.sourceText hasSuffix:@" 后续"],
                                  "promote draft and keep concurrent typing");
                            [self.text.undoManager undo];
                            check(!self.dirty && self.text.undoManager.canUndo, "first save keeps undo history");
                            [self checkAutosave:url next:next];
                        });
                    });
                });
            });
        }];
    });
}

- (void)checkAutosave:(NSURL *)url next:(dispatch_block_t)next {
    [self setPreference:@"autoSaveMode" value:2];
    typeEnd(self.text,@" 潮汐");
    NSString *edited = self.sourceText;
    NSUInteger index = self.currentIndex;
    [self selectTab:0];
    until(^BOOL{ return recordCount() == 1; }, ^{
        check(diskEquals(url,@"# 海边 🧭"), "interval mode keeps a separate checkpoint");
        [self setPreference:@"autoSaveMode" value:1];
        until(^BOOL{ return !self.saving && diskEquals(url,edited) && !recordCount(); }, ^{
            check(!self.hasChanges && self.currentIndex == 0, "autosave in background keeps focus");
            [self selectTab:index];
            fixture(url.lastPathComponent,@"# 外部版本");
            until(^BOOL{ return !self.notice.hidden; }, ^{
                self.notice.onIgnore();
                typeEnd(self.text,@" 本地");
                dispatch_after(dispatch_time(DISPATCH_TIME_NOW,550*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
                    check(!self.window.attachedSheet && self.dirty && diskEquals(url,@"# 外部版本") &&
                          recordCount() == 1, "ignore does not allow automatic overwrite");
                    [self closeTab:index];
                    [self.window endSheet:self.window.attachedSheet returnCode:NSAlertThirdButtonReturn];
                    until(^BOOL{ return self.tabURLs.count == 1 && !recordCount(); }, ^{
                        [self checkRecovery:next];
                    });
                });
            });
        });
    });
}

- (void)checkRecovery:(dispatch_block_t)next {
    NSString *base = @"\uFEFF# 原始\r\n";
    NSString *edited = [base stringByAppendingString:@"待恢复 🧭"];
    NSURL *url = fixture(@"恢复.md", [@"\uFEFF" stringByAppendingString:base]);
    uint64_t revision = jmd_file_revision(url.fileSystemRepresentation,NULL,revisionError);
    // Releasing this lease without clearing it simulates a previous owner.
    [[JMDCheckpoint new] writeURL:url original:base text:edited bom:YES revision:revision completion:^(NSString *error) {
        check(!error && recordCount() == 1, "named recovery seed");
        fixture(url.lastPathComponent,@"外部更新");
        [self showHome:nil];
        until(^BOOL{ return self.recoveryCount == 1; }, ^{
            JMDWelcome *home = (JMDWelcome *)self.window.firstResponder;
            check(home.recoveryCount == 1, "startup recovery action");
            home.onRecover();
            until(^BOOL{ return self.window.attachedSheet != nil; }, ^{
                [self.window endSheet:self.window.attachedSheet returnCode:NSAlertFirstButtonReturn];
                until(^BOOL{ return !self.home && !self.notice.hidden; }, ^{
                    check(self.dirty && [self.sourceText isEqual:edited] && self.text.editable &&
                          diskEquals(url,@"外部更新"), "recovery respects BOM, CRLF and external changes");
                    [self saveDocument:nil];
                    until(^BOOL{ return self.comparison.ready; }, ^{
                        check(self.comparison.conflict, "manual save after recovery rechecks disk");
                        self.comparison.onIgnore();
                        dispatch_async(dispatch_get_main_queue(), ^{
                            [self closeTab:self.currentIndex];
                            [self.window endSheet:self.window.attachedSheet returnCode:NSAlertThirdButtonReturn];
                            until(^BOOL{ return self.tabURLs.count == 1 && !recordCount(); }, ^{
                                check(!self.hasChanges && self.currentIndex == 0, "closed tab is no longer active");
                                [self checkRestoredUndo:next];
                            });
                        });
                    });
                });
            });
        });
    }];
}

- (void)checkRestoredUndo:(dispatch_block_t)next {
    NSURL *url = fixture(@"空文件.md",@"");
    uint64_t revision = jmd_file_revision(url.fileSystemRepresentation,NULL,revisionError);
    [[JMDCheckpoint new] writeURL:url original:@"" text:@"恢复内容" bom:NO revision:revision completion:^(NSString *error) {
        check(!error, "checkpoint for an empty document");
        [self recoverDocuments:nil];
        until(^BOOL{ return self.window.attachedSheet != nil; }, ^{
            [self.window endSheet:self.window.attachedSheet returnCode:NSAlertFirstButtonReturn];
            until(^BOOL{ return self.dirty; }, ^{
                [self.text insertText:@"" replacementRange:NSMakeRange(0,self.text.string.length)];
                [self.text breakUndoCoalescing];
                check(!self.dirty, "temporarily back to original");
                [self.text.undoManager undo];
                dispatch_after(dispatch_time(DISPATCH_TIME_NOW,550*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
                    check(self.dirty && [self.sourceText isEqual:@"恢复内容"] && diskEquals(url,@"") &&
                          recordCount()==1, "undo cannot grant permission to autosave a restored version");
                    [self saveDocument:nil];
                    until(^BOOL{ return !self.saving && !self.dirty && !recordCount(); }, ^{
                        check(diskEquals(url,@"恢复内容"), "manual save authorizes restored content");
                        [self setPreference:@"multiTab" value:0];
                        [self checkReviewTimers:url next:next];
                    });
                });
            });
        });
    }];
}

- (void)checkReviewTimers:(NSURL *)file next:(dispatch_block_t)next {
    JMDReader *other = [[JMDReader alloc] initWithDefaults:self.defaults];
    [other newDocument:nil];
    typeEnd(other.text,@"第二份");
    typeEnd(self.text,@"不写入");
    [JMDReader reviewReaders:@[self,other] keepingCurrent:NO completion:^(BOOL ok) {
        check(!ok && self.dirty && other.dirty, "cancel in another window keeps both drafts");
        [self setPreference:@"autoSaveMode" value:0];
        [other.window close];
        [self.text.undoManager undo];
        until(^BOOL{ return !self.dirty && !recordCount(); }, next);
    }];
    [self.window endSheet:self.window.attachedSheet returnCode:NSAlertThirdButtonReturn];
    until(^BOOL{ return other.window.attachedSheet != nil; }, ^{
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW,550*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
            check(self.dirty && diskEquals(file,@"恢复内容") && recordCount()==2,
                  "no automatic writes between discard confirmations");
            [other.window endSheet:other.window.attachedSheet returnCode:NSAlertSecondButtonReturn];
        });
    });
}

static BOOL folded(JMDTextView *text, NSString *token) {
    NSUInteger pos = [text.string rangeOfString:token].location;
    if (pos == NSNotFound) return NO;
    NSLayoutManager *layout = text.layoutManager;
    NSUInteger glyph = [layout glyphIndexForCharacterAtIndex:pos];
    return (layout.numberOfGlyphs > glyph) && ([layout propertyForGlyphAtIndex:glyph] & NSGlyphPropertyNull);
}

- (void)checkObsidian:(dispatch_block_t)next {
    NSString *base = @"[[#灯塔|前往]] 和 ==灯火==\r\n\r\n# 灯塔\r\n\r\n旧码头\r\n\r\n`==保留==`";
    NSURL *doc = fixture(@"可选扩展.md",base);
    [self setPreference:@"multiTab" value:1];
    [self openURL:doc];
    [self afterLoads:^{
        JMDTextView *text = self.text;
        check([text.string hasPrefix:@"[[#灯塔|前往]] 和 ==灯火=="],"extension is opt-in");
        text.selectedRange = [text.string rangeOfString:@"旧码头"];
        NSMenu *extensions = [[self menuForCommand:JMDPreferences] itemWithTitle:@"扩展"].submenu;
        [extensions performActionForItemAtIndex:[extensions indexOfItemWithTitle:@"Obsidian 兼容语法"]];
        [self afterLoads:^{
            NSRange lit = [text.string rangeOfString:@"灯火"];
            check([text.string hasPrefix:@"前往 和 灯火"] && [text.string containsString:@"==保留=="] &&
                [text.textStorage attribute:NSBackgroundColorAttributeName atIndex:lit.location effectiveRange:NULL] &&
                NSEqualRanges(text.selectedRange,[text.string rangeOfString:@"旧码头"]),
                "projection changes preserve selection and code");
            [self editInstant:nil];
            check([text runFormat:JMDFmtBold] && self.dirty, "editor remains writable");
            [self previewDocument:nil];
            [self afterLoads:^{
                check(!text.editable && [text.string hasPrefix:@"前往 和 灯火"],"extension also applies to edits");
                NSUInteger first = self.currentIndex;
                [self newDocument:nil];
                [self setPreference:@"obsidian" value:NO];
                [self selectTab:first];
                [self afterLoads:^{
                    check([text.string hasPrefix:@"[[#灯塔|前往]] 和 ==灯火=="],"background tab uses current setting");
                    [self editSource:nil];
                    [text.undoManager undo];
                    check([text.string isEqual:base] && !self.dirty && diskEquals(doc,base),
                          "change syntax without mutating source or undo history");
                    [self setPreference:@"multiTab" value:0];
                    next();
                }];
            }];
        }];
    }];
}

- (void)checkAttachments:(dispatch_block_t)next {
    NSString *base = @"[TOC]\r\n\r\n# 海边\r\n\r\n🌊潮汐[^a]\r\n\r\n[^a]: 观察记录";
    NSURL *doc = fixture(@"脚注和图片.md",base);
    [self openURL:doc];
    [self afterLoads:^{
        JMDTextView *text = self.text;
        void (^follow)(NSRange,NSRange) = ^(NSRange from, NSRange to) {
            check(from.location!=NSNotFound && to.location!=NSNotFound && from.location!=to.location,
                  "generated link and anchor are distinct");
            id link = [text.textStorage attribute:NSLinkAttributeName atIndex:from.location effectiveRange:NULL];
            check(link && [self textView:text clickedOnLink:link atIndex:from.location] &&
                  text.selectedRange.location==to.location,"navigate by UTF16 display offset");
        };
        follow([text.string rangeOfString:@"海边"],[text.string rangeOfString:@"海边" options:NSBackwardsSearch]);
        NSRange first = [text.string rangeOfString:@"[1]"];
        NSRange last = [text.string rangeOfString:@"[1]" options:NSBackwardsSearch];
        follow(first,last);
        follow(last,first);
        [self editSource:nil];
        text.selectedRange = NSMakeRange(base.length,0);
        [text.layoutManager ensureLayoutForTextContainer:text.textContainer];
        NSRect line = [text.layoutManager lineFragmentRectForGlyphAtIndex:
            [text.layoutManager glyphIndexForCharacterAtIndex:base.length-1] effectiveRange:NULL];
        NSPoint click = NSMakePoint(text.textContainerOrigin.x+4,text.textContainerOrigin.y+NSMaxY(line)+2);
        check([text placeContinuationAtPoint:click] && !self.dirty && !text.undoManager.canUndo,
              "virtual caret only");
        [text insertText:@"🧭\n潮" replacementRange:NSMakeRange(NSNotFound,0)];
        check([text.string isEqual:[base stringByAppendingString:@"\r\n🧭\r\n潮"]],"gap and paste use CRLF");
        [text.undoManager undo];
        check([text.string isEqual:base] && !self.dirty,"undo gap together with input");
        [self editInstant:nil];
        NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL pixelsWide:2 pixelsHigh:2
            bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace
            bytesPerRow:0 bitsPerPixel:0];
        memset(rep.bitmapData,0xff,rep.bytesPerRow*2);
        NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
        text.selectedRange = [base rangeOfString:@"潮汐"];
        text.onImage(nil,png);
        until(^BOOL { return [text.string containsString:@"![潮汐](image-"]; }, ^{
            NSString *tail = [text.string componentsSeparatedByString:@"![潮汐]("].lastObject;
            NSString *filename = [tail componentsSeparatedByString:@")"].firstObject;
            NSURL *image = [directory URLByAppendingPathComponent:filename];
            check([[NSData dataWithContentsOfURL:image] isEqual:png] && diskEquals(doc,base),
                  "new image lives beside the original Markdown");
            [text.undoManager undo];
            check(!self.dirty && [text.string isEqual:base] && [[NSData dataWithContentsOfURL:image] isEqual:png],
                  "undo keeps image for redo");
            [text.undoManager redo];
            NSURL *copy = [directory URLByAppendingPathComponent:@"图片副本.md"];
            NSString *snapshot = self.sourceText;
            [self exportSnapshot:snapshot from:doc to:copy completion:^(NSString *error) {
                check(!error && diskEquals(copy,snapshot) && diskEquals(doc,base) &&
                      [self.window.representedURL isEqual:doc] && self.dirty, "Markdown export keeps source binding");
                [text.undoManager undo];
                [self checkObsidian:next];
            }];
        });
    }];
}

- (void)checkTableCommands:(dispatch_block_t)next {
    [self setPreference:@"interactiveTables" value:NO];
    NSString *base = @"---\r\ntitle: '原文' # 注释\r\ntags: [天气, 海岸]\r\nunknown: {k: true}\r\n---\r\n"
        @"# 记录\r\n\r\n| 地点 | 天气 |\r\n| :--- | ---: |\r\n| 码头 | 晴 |\r\n| 灯塔 | 阴 |\r\n";
    NSURL *url = fixture(@"表格与导出.md",base);
    [self openURL:url];
    [self afterLoads:^{
        JMDTextView *text = self.text;
        [self editInstant:nil];
        NSRange place = [base rangeOfString:@"码头"];
        check([text selectCellAt:place.location editing:NO] && NSEqualRanges(text.selectedRange,place),
              "select GFM cell");
        [text insertTab:nil];
        check(NSEqualRanges(text.selectedRange,[base rangeOfString:@"晴"]) && !text.undoManager.canUndo,
              "Tab navigates without mutation");
        [text insertBacktab:nil];
        check([text selectCellAt:place.location editing:YES] && text.cellEditor &&
              [text finishCell:NO] && !self.dirty, "cancel inline cell editor");
        [self.window makeFirstResponder:text];
        text.selectedRange = [base rangeOfString:@"地点"];
        check([text pasteCellsIfSelected:@"不可\t覆盖"] && [text.string isEqual:base] &&
              !text.undoManager.canUndo, "TSV cannot damage the header when grid paste rejects it");
        text.selectedRange = place;
        check([text pasteCellsIfSelected:@"A|B\t多云\n海岛\t晴"] &&
              [text.string containsString:@"| A\\|B | 多云 |\r\n| 海岛 | 晴 |"], "rectangle paste escapes pipes");
        text.selectedRange = NSUnionRange([text.string rangeOfString:@"A\\"],[text.string rangeOfString:@"晴"]);
        check([[text copyCells] isEqual:@"A|B\t多云\n海岛\t晴"], "copy rectangle as TSV");
        [text.undoManager undo];
        check([text.string isEqual:base] && !self.dirty, "rectangle undo restores CRLF and YAML");
        text.selectedRange = place;
        check([text pasteCellsIfSelected:@"A|B"] && [text.string containsString:@"| A\\|B | 晴 |"],
              "single cell paste escapes pipes");
        check([[text copyCells] isEqual:@"A|B"], "full-cell copy removes only the escaped pipe");
        [text.undoManager undo];
        text.selectedRange = NSUnionRange([base rangeOfString:@"晴"],[base rangeOfString:@"灯塔"]);
        check([text pasteCellsIfSelected:@"西岸\t雾\n东岸\t雨"] &&
              [text.string containsString:@"| 西岸 | 雾 |\r\n| 东岸 | 雨 |"],
              "bottom-left to top-right rectangle pastes from upper left");
        [text.undoManager undo];
        text.selectedRange = place;
        check([text runTable:JMDJumpToCell argument:@"2,1"] &&
              NSEqualRanges(text.selectedRange,[base rangeOfString:@"阴"]) && !text.undoManager.canUndo,
              "go to source row after filtering without changing document");
        check([text runTable:JMDMoveRowTo argument:@"1"] && [text.string containsString:@"| 灯塔 | 阴 |\r\n| 码头 | 晴 |"],
              "reorder an ordinary row");
        [text.undoManager undo];
        text.selectedRange = place;
        check([text runTable:JMDMoveColumnTo argument:@"1"] &&
              [text.string containsString:@"| 天气 | 地点 |\r\n| ---: | :--- |\r\n| 晴 | 码头 |"],
              "move a column together with its alignment and data");
        [text.undoManager undo];
        check([text.string isEqual:base] && !self.dirty, "reorder restores source on undo");
        check([text editProperty:@"tags" value:@"天气\n海岛"] && [text.string containsString:@"'天气', '海岛'"] &&
              [text.string containsString:@"unknown: {k: true}"], "edit tags without changing unknown YAML");
        [text.undoManager undo];
        text.selectedRange = place;
        check([text runFormat:JMDFmtBold] && self.dirty, "export an unsaved snapshot");
        NSString *snapshot = self.sourceText;
        NSURL *html = [directory URLByAppendingPathComponent:@"文档.html"];
        NSURL *pdf = [directory URLByAppendingPathComponent:@"文档.pdf"];
        [self exportSnapshot:snapshot from:url to:html completion:^(NSString *error) {
            check(!error && [diskText(html) containsString:@"<strong>码头</strong>"], "HTML uses editor content");
            [self exportSnapshot:snapshot from:url to:pdf completion:^(NSString *error) {
                check(!error && [NSData dataWithContentsOfURL:pdf].length>64 && self.dirty &&
                    [self.window.representedURL isEqual:url] && [self.sourceText isEqual:snapshot] &&
                    diskEquals(url,base), "PDF leaves editor and disk intact");
                [self exportSnapshot:snapshot from:url to:url completion:^(NSString *failure) {
                    check(failure.length && diskEquals(url,base), "export cannot replace original source");
                    [text.undoManager undo];
                    check(!self.dirty, "export adds no undo step");
                    [self checkAttachments:next];
                }];
            }];
        }];
    }];
}

- (void)checkCommands:(dispatch_block_t)next {
    NSString *sample = NSProcessInfo.processInfo.environment[@"JMD_INSTANT_SAMPLE"];
    NSString *base = [NSString stringWithContentsOfFile:sample encoding:NSUTF8StringEncoding error:NULL];
    check([base containsString:@"旧码头"], "instant fixture");
    NSString *bold = [base stringByReplacingOccurrencesOfString:@"旧码头" withString:@"**旧码头**"];
    NSURL *url = fixture(@"北岛观测笔记.md",base);
    [self openURL:url];
    [self afterLoads:^{
        JMDTextView *text = self.text;
        [self editInstant:nil];
        NSRange label = [base rangeOfString:@"旧码头"];
        text.selectedRange = label;
        NSMenu *modes = [[self menuForCommand:JMDView] itemWithTitle:@"编辑工具栏"].submenu;
        [modes performActionForItemAtIndex:JMDToolbarHidden];
        check(self.formatBar.hidden, "hide format bar");
        [modes performActionForItemAtIndex:JMDToolbarTop];
        check(!self.formatBar.hidden && !text.undoManager.canUndo &&
              NSMinY(self.formatBar.frame)>=NSMaxY(text.enclosingScrollView.frame), "pinning is not an edit");
        [modes performActionForItemAtIndex:JMDToolbarFloat];
        [self.window.contentView layoutSubtreeIfNeeded];
        check(NSMaxY(self.formatBar.frame)<=NSMinY(text.enclosingScrollView.frame) &&
              !NSIntersectsRect(self.status.frame,self.formatBar.frame), "float clears text and status");
        NSButton *button = [self.formatBar button:JMDFmtBold];
        [button sendAction:button.action to:button.target];
        check(self.dirty && [text.string isEqual: bold] && self.window.firstResponder==text &&
              NSEqualRanges(text.selectedRange,[bold rangeOfString:@"旧码头"]), "toolbar on current selection");
        [self editSource:nil];
        [text.undoManager undo];
        check(!self.dirty && [text.string isEqual:base], "one-step source undo");
        [self editInstant:nil];
        [text.undoManager redo];
        check([text.string isEqual:bold], "instant redo");
        text.selectedRange = [bold rangeOfString:@"旧码头"];
        NSEvent *shortcut = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
            modifierFlags:NSEventModifierFlagCommand timestamp:0 windowNumber:self.window.windowNumber
            context:nil characters:@"b" charactersIgnoringModifiers:@"b" isARepeat:NO keyCode:11];
        check([self.window performKeyEquivalent:shortcut] && [text.string isEqual:base], "shortcut toggles bold");
        text.selectedRange = label;
        NSMenu *formats = [[self menuForCommand:JMDView] itemWithTitle:@"格式"].submenu;
        [formats performActionForItemAtIndex:[formats indexOfItemWithTitle:@"加粗"]];
        check([text.string isEqual:bold], "menu and shortcut agree");
        NSRange task = [bold rangeOfString:@"确认潮汐时间"];
        text.selectedRange = NSMakeRange(NSMaxRange(task),0);
        [text insertNewline:nil];
        NSString *eol = text.sourceLineBreak;
        check([text.string containsString:[NSString stringWithFormat:@"确认潮汐时间%@- [ ] %@",eol,eol]],
              "continue unchecked task with document line break");
        [text insertTab:nil];
        check([text.string containsString:[NSString stringWithFormat:@"确认潮汐时间%@  - [ ] ",eol]], "indent list item");
        [text insertBacktab:nil];
        [text insertNewline:nil];
        check([text.string containsString:[NSString stringWithFormat:@"确认潮汐时间%@%@",eol,eol]], "exit empty item");
        for (int i=0;i<4;i++) [text.undoManager undo];
        check([text.string isEqual:bold], "each list action is one undo");
        [self toggleFocus:nil];
        check(self.formatBar.hidden, "focus hides format bar");
        [self toggleFocus:nil];
        [self saveDocument:nil];
        until(^BOOL{ return !self.saving; }, ^{
            check(!self.dirty && diskEquals(url,bold), "saved exact command result");
            JMDReader *fresh = [[JMDReader alloc] initWithDefaults:self.defaults];
            [fresh openURL:url];
            until(^BOOL{ return fresh.window && !fresh.pendingURL; }, ^{
                check([fresh.sourceText isEqual:bold], "reopen formatted document");
                [fresh.window close];
                [self checkTableCommands:next];
            });
        });
    }];
}

- (void)checkInstant:(dispatch_block_t)next {
    NSString *base = @"# 标题 🧭\r\n\r\n**白色灯塔** 和 `code`\r\n\r\n[岸边](coast.md)\r\n\r\n"
                     @"- [ ] 检查相机\r\n\r\n```md\r\n- [ ] 代码 **原样**\r\n```\r\n";
    NSURL *url = fixture(@"即时.md", [@"\uFEFF" stringByAppendingString:base]);
    [self openURL:url];
    [self afterLoads:^{
        JMDTextView *text = self.text;
        text.selectedRange = [text.string rangeOfString:@"灯塔"];
        NSButton *pencil = [self.header button:JMDInstant];
        [pencil sendAction:pencil.action to:pencil.target];
        check(self.instant && text.editable && !text.richText && !self.dirty &&
              [self.status.detail containsString:@"即时编辑"] && [text.string isEqual:base] &&
              NSEqualRanges(text.selectedRange,[base rangeOfString:@"灯塔"]), "enter instant with raw selection");
        NSFont *head = [text.textStorage attribute:NSFontAttributeName atIndex:2 effectiveRange:NULL];
        check(head.pointSize > self.style.fontSize && folded(text,@"#") && folded(text,@"coast.md") &&
              !folded(text,@"**白色") && !folded(text,@"**原样"), "instant styles and active line");
        text.selectedRange = [base rangeOfString:@"岸边"];
        check(folded(text,@"**白色") && !folded(text,@"coast.md"), "reveal destination at caret");
        [self setPreference:@"palette" value:8];
        check(self.instant && folded(text,@"**白色") && !self.dirty && !text.undoManager.canUndo,
              "restyle is not an edit");
        [self setPreference:@"palette" value:0];
        [self checkInstantTask:base];
        text.selectedRange = NSMakeRange([base rangeOfString:@"coast.md"].location+3,0);
        NSRange caret = text.selectedRange;
        [self previewDocument:nil];
        [self afterLoads:^{
            check(!self.showingSource, "preview after editing and undo");
            [self toggleSource:nil];
            check(self.instant && NSEqualRanges(caret,text.selectedRange), "restore caret inside folded syntax");
            [self toggleEditor:nil];
            check(!self.instant && self.showingSource && NSEqualRanges(text.selectedRange,caret) &&
                  !folded(text,@"**白色") && [text.string isEqual:base], "instant to full source exactly");
            [self previewDocument:nil];
            [self editSource:nil];
            text.selectedRange = [base rangeOfString:@"coast.md"];
            [self previewDocument:nil];
            NSRange labelEnd = text.selectedRange;
            text.selectedRange = NSMakeRange(0,0);
            text.selectedRange = labelEnd;
            [self editInstant:nil];
            check(!text.selectedRange.length, "new preview caret cannot select a previous URL");
            [self previewDocument:nil];
            text.onInstant([text.string rangeOfString:@"白色"]);
            check(self.instant && NSEqualRanges(text.selectedRange,[base rangeOfString:@"白色"]), "edit at preview location");
            [text insertText:@"红色" replacementRange:text.selectedRange];
            [text breakUndoCoalescing];
            NSString *edited = [base stringByReplacingOccurrencesOfString:@"白色" withString:@"红色"];
            check(self.dirty && [self.sourceText isEqual:edited], "instant edits only selected source");
            [self editSource:nil];
            [text.undoManager undo];
            check(!self.dirty && [text.string isEqual:base], "undo instant edit in source");
            typeEnd(text,@"\n~~旧时间~~");
            [self editInstant:nil];
            [text.undoManager undo];
            check(!self.dirty && [text.string isEqual:base], "undo source typing in instant");
            [text.undoManager redo];
            text.selectedRange = NSMakeRange(0,0);
            until(^BOOL{ return folded(text,@"~~旧时间"); }, ^{
                NSString *latest = [base stringByAppendingString:@"\r\n~~旧时间~~"];
                check([self.sourceText isEqual:latest], "live strike and CRLF");
                [self previewDocument:nil];
                [self afterLoads:^{
                    check(!self.showingSource && [text.string containsString:@"旧时间"] &&
                        ![text.string containsString:@"~~旧时间"], "preview uses instant snapshot");
                    [self toggleSource:nil];
                    check(self.instant && [self.sourceText isEqual:latest], "toggle remembers instant mode");
                    [self saveDocument:nil];
                    until(^BOOL{ return !self.saving; }, ^{
                        check(!self.dirty && diskEquals(url,[@"\uFEFF" stringByAppendingString:latest]),
                              "instant save preserves BOM and every hidden marker");
                        [self checkInstantComposition:url next:next];
                    });
                }];
            });
        }];
    }];
}

- (void)checkInstantTask:(NSString *)base {
    JMDTextView *text = self.text;
    [text.layoutManager ensureLayoutForTextContainer:text.textContainer];
    NSRange box = [base rangeOfString:@"[ ]"];
    NSRange glyphs = [text.layoutManager glyphRangeForCharacterRange:box actualCharacterRange:NULL];
    NSRect bounds = [text.layoutManager boundingRectForGlyphRange:glyphs inTextContainer:text.textContainer];
    NSPoint point = NSMakePoint(NSMidX(bounds)+text.textContainerOrigin.x,NSMidY(bounds)+text.textContainerOrigin.y);
    check([text.instantLayout toggleTaskAtPoint:point] && [text.string containsString:@"[x] 检查相机"],
          "click a folded task checkbox");
    [text.undoManager undo];
    check([text.string isEqual:base] && !self.dirty, "undo checkbox");
    text.selectedRange = [base rangeOfString:@"检查相机"];
    check([text.instantLayout toggleSelectedTask] && [text.string containsString:@"[x] 检查相机"], "toggle active task");
    [text.undoManager undo];
    text.selectedRange = [base rangeOfString:@"代码"];
    check(![text.instantLayout toggleSelectedTask] && !self.dirty, "literal task syntax stays intact");
    text.selectedRange = NSMakeRange(text.string.length,0);
    typeEnd(text,@"\n- [ ] 新增任务");
    check([text.instantLayout toggleSelectedTask] && [text.string hasSuffix:@"[x] 新增任务"],
          "toggle before the next parse finishes");
    [text.undoManager undo];
    [text.undoManager undo];
    check(!self.dirty && [text.string isEqual:base], "task and insertion undo separately");
    NSRange strong = [base rangeOfString:@"**白色灯塔**"];
    [text insertText:@"测试" replacementRange:strong];
    [text breakUndoCoalescing];
    [self setPreference:@"fontSize" value:24];
    [text.undoManager undo];
    NSFont *font = [text.textStorage attribute:NSFontAttributeName atIndex:strong.location+2 effectiveRange:NULL];
    check(font.pointSize == 24, "undo reconciles the current theme");
    [text insertText:@"测试" replacementRange:strong];
    [text breakUndoCoalescing];
    [self editSource:nil];
    [text.undoManager undo];
    font = [text.textStorage attribute:NSFontAttributeName atIndex:strong.location+2 effectiveRange:NULL];
    NSFont *marker = [text.textStorage attribute:NSFontAttributeName atIndex:strong.location effectiveRange:NULL];
    // The system can substitute a CJK face for glyphs missing in the monospace font.
    check(!self.dirty && font.pointSize == 23 && [marker isEqual:self.style.sourceAttributes[NSFontAttributeName]],
          "undo cannot restore instant styling in source");
    [self setPreference:@"fontSize" value:16];
    [self editInstant:nil];
}

- (void)checkInstantComposition:(NSURL *)url next:(dispatch_block_t)next {
    JMDTextView *text = self.text;
    [self setPreference:@"autoSaveMode" value:1];
    NSData *before = [NSData dataWithContentsOfURL:url];
    text.selectedRange = NSMakeRange(text.string.length,0);
    [text setMarkedText:@"hai" selectedRange:NSMakeRange(3,0) replacementRange:NSMakeRange(NSNotFound,0)];
    NSString *marked = text.string.copy;
    NSButton *button = [self.formatBar button:JMDFmtBold];
    [button sendAction:button.action to:button.target];
    check([text.string isEqual:marked] && text.hasMarkedText, "toolbar leaves ongoing composition alone");
    [self toggleEditor:nil];
    [self setPreference:@"fontSize" value:25];
    check(self.instant && text.hasMarkedText, "marked input blocks editor switch");
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,450*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
        check(text.hasMarkedText && [before isEqualToData:[NSData dataWithContentsOfURL:url]],
              "no autosave or reformat during composition");
        [text insertText:@"海" replacementRange:NSMakeRange(NSNotFound,0)];
        until(^BOOL{ return !self.dirty && !self.saving && [diskText(url) hasSuffix:@"海"]; }, ^{
            [self setPreference:@"autoSaveMode" value:0];
            check(!text.hasMarkedText && [self.sourceText hasSuffix:@"海"], "autosave committed text");
            NSFont *font = [text.textStorage attribute:NSFontAttributeName atIndex:2 effectiveRange:NULL];
            check(font.pointSize > 40, "restyle after composition");
            [self setPreference:@"fontSize" value:16];
            next();
        });
    });
}

- (void)checkEditing:(dispatch_block_t)next {
    NSString *start = @"# 标题\r\n\r\n第一段 🧭";
    NSString *bom = @"\uFEFF";
    NSURL *url = fixture(@"编辑.md",[bom stringByAppendingString:start]);
    [self openURL:url];
    [self selectTab:0]; // Cycling a single tab must not suppress the replacement's display.
    [self afterLoads:^{
        [self toggleSource:nil];
        JMDTextView *text = self.text;
        check(text.editable && text.allowsUndo && !text.richText && [self.sourceText isEqual:start], "plain source");
        text.selectedRange = NSMakeRange(start.length,0);
        [text insertNewline:nil];
        typeEnd(text,@"\n## 新标题\n\n**内容**");
        NSString *edited = [start stringByAppendingString:@"\r\n\r\n## 新标题\r\n\r\n**内容**"];
        check(self.dirty && self.window.documentEdited && [self.sourceText isEqual:edited], "dirty CRLF insertion");
        check(diskEquals(url,[bom stringByAppendingString:start]), "no autosave");
        [self toggleSource:nil];
        [self afterLoads:^{
            check(!text.editable && !self.showingSource && [text.string containsString:@"新标题"] &&
                  ![text.string containsString:@"**"] && self.outline.headingCount == 2, "in-memory preview");
            [self toggleSource:nil];
            check([text.string isEqual:edited] && text.undoManager.canUndo, "editor survives preview");
            [text.undoManager undo];
            check(!self.dirty && [text.string isEqual:start] && text.undoManager.canRedo, "undo entire input group");
            [text.undoManager redo];
            check(self.dirty && [self.sourceText isEqual:edited], "redo exact source");
            [self saveDocument:nil];
            check(self.saving, "asynchronous save");
            typeEnd(text,@"续写");
            until(^BOOL{ return !self.saving; }, ^{
                check(self.dirty && diskEquals(url,[bom stringByAppendingString:edited]) &&
                      [self.sourceText hasSuffix:@"续写"], "typing during write remains dirty");
                [text.undoManager undo];
                check(!self.dirty && [text.string isEqual:edited], "undo to saved snapshot");
                [text.undoManager redo];
                [self toggleSource:nil];
                [self afterLoads:^{
                    check(!self.showingSource && self.dirty, "save from preview");
                    [self saveDocument:nil];
                    until(^BOOL{ return !self.saving; }, ^{
                        check(!self.dirty && !self.window.documentEdited && self.notice.hidden &&
                              diskEquals(url,[bom stringByAppendingString:self.sourceText]), "BOM and saved state");
                        [self checkConflict:url next:next];
                    });
                }];
            });
        }];
    }];
}

- (void)checkConflict:(NSURL *)url next:(dispatch_block_t)next {
    [self toggleSource:nil];
    typeEnd(self.text,@"本地");
    NSString *local = self.sourceText;
    fixture(url.lastPathComponent,@"# 外部第 1 次");
    until(^BOOL{ return !self.notice.hidden; }, ^{
        check(self.notice.dirty, "red notice for dirty source");
        self.notice.onIgnore();
        [self saveDocument:nil];
        until(^BOOL{ return self.comparison.ready; }, ^{
            check(self.comparison.conflict && !self.comparison.stale &&
                [diskText(url) hasSuffix:@"第 1 次"] && [self.sourceText isEqual:local], "ignore never authorizes overwrite");
            fixture(url.lastPathComponent,@"# 外部第 2 次");
            until(^BOOL{ return self.comparison.stale; }, ^{
                self.comparison.onOverwrite();
                check(self.comparison.sheet != nil && !self.saving, "stale overwrite blocked");
                [self.comparison refresh];
                until(^BOOL{ return self.comparison.ready; }, ^{
                    check(!self.comparison.stale,"fresh conflict version");
                    self.comparison.onOverwrite();
                    NSWindow *confirm = self.window.attachedSheet;
                    check(confirm != nil,"confirm overwrite");
                    fixture(url.lastPathComponent,@"# 外部第 3 次");
                    [self.window endSheet:confirm returnCode:NSAlertSecondButtonReturn];
                    until(^BOOL{ return self.comparison.ready; }, ^{
                        check(self.dirty && [self.sourceText isEqual:local] && [diskText(url) hasSuffix:@"第 3 次"],
                            "second check after confirmation");
                        self.comparison.onOverwrite();
                        [self.window endSheet:self.window.attachedSheet returnCode:NSAlertSecondButtonReturn];
                        until(^BOOL{ return !self.saving && !self.dirty; }, ^{
                            check(diskEquals(url,[@"\uFEFF" stringByAppendingString:local]) &&
                                  self.notice.hidden, "explicit overwrite only confirmed version");
                            [self checkEditTabs:next];
                        });
                    });
                });
            });
        });
    });
}

// Keep a dirty editor in each tab and exercise actual sheet cancellation.
// Changing a preference must not bypass the close guard.
- (void)checkEditTabs:(dispatch_block_t)next {
    [self setPreference:@"multiTab" value:1];
    NSString *left = self.sourceText;
    [self editInstant:nil];
    typeEnd(self.text,@"甲");
    NSURL *right = fixture(@"编辑-副本.md",@"\uFEFF\uFEFF# 文本\r\n");
    [self openURL:right];
    [self afterLoads:^{
        [self toggleSource:nil];
        check(!self.instant && [self.text.string hasPrefix:@"\uFEFF#"], "literal U+FEFF after file BOM");
        typeEnd(self.text,@"乙");
        [self selectTab:0];
        check(self.instant && self.dirty && [self.text.string isEqual:[left stringByAppendingString:@"甲"]],
              "restore first draft and its instant editor");
        [self.text.undoManager undo];
        check(!self.dirty && [self.text.string isEqual:left] && self.hasChanges, "undo isolated from second draft");
        [self setPreference:@"multiTab" value:0];
        check(!self.instant && self.window.attachedSheet && self.currentIndex == 1, "review hidden source tab");
        [self.window endSheet:self.window.attachedSheet returnCode:NSAlertSecondButtonReturn];
        dispatch_async(dispatch_get_main_queue(), ^{
            check(self.multiple && self.tabURLs.count == 2 && self.dirty && [self.text.string hasSuffix:@"乙"],
                  "cancel retains all drafts");
            [self closeTab:1];
            check(self.window.attachedSheet != nil, "close guard");
            [self.window endSheet:self.window.attachedSheet returnCode:NSAlertFirstButtonReturn];
            until(^BOOL{ return self.tabURLs.count == 1; }, ^{
                check(diskEquals(right,@"\uFEFF\uFEFF# 文本\r\n乙") && !self.hasChanges && [self.sourceText isEqual:left],
                      "save before closing only that tab");
                [self setPreference:@"multiTab" value:0];
                next();
            });
        });
    }];
}

- (void)checkReadingTools:(dispatch_block_t)next {
    NSString *hits = [@"" stringByPaddingToLength:780 withString:@" 🧭Aa " startingAtIndex:0];
    NSString *source = [@"---\ntitle: Aa\ntags: [甲, 乙]\nroute: {x: 1}\n---\n# 阅读\n\naa" stringByAppendingString:hits];
    NSURL *url = fixture(@"工具.md",source);
    [self openURL:url];
    [self afterLoads:^{
        JMDTextView *text = self.text;
        check([text.string hasPrefix:@"阅读"] && ![text.string containsString:@"title:"], "hidden YAML");
        check(!self.findBar && self.notice.hidden, "idle reading");
        [self.status performClick:nil];
        check([self.status escape] && ![self.status escape], "pin and close status card");
        self.status.onPlacement(YES);
        [self.window.contentView layoutSubtreeIfNeeded];
        JMDProperties *properties = self.properties;
        check(properties && !properties.hidden && properties.expanded &&
              NSMaxY(properties.frame) < text.textContainerOrigin.y, "top properties clear first line");
        NSView *frame = self.window.contentView.superview;
        NSPoint p = [properties convertPoint:NSMakePoint(30,14) toView:frame.superview];
        NSView *toggle = [frame hitTest:p];
        check([toggle isKindOfClass:NSButton.class], "property header hit test");
        [(NSButton *)toggle performClick:nil];
        check(!properties.expanded && NSHeight(properties.frame) == 34, "fold metadata");
        properties.onSource();
        check(self.showingSource && properties.hidden && [text.string isEqual:source], "inspect raw YAML");
        [self toggleSource:nil];
        check(!properties.hidden && !properties.expanded, "restore collapsed properties");
        [self.window setContentSize:NSMakeSize(400,460)];
        [self find:nil];
        NSRect card = [properties convertRect:properties.bounds toView:self.window.contentView];
        check(!NSIntersectsRect(card,self.findBar.frame), "find leaves metadata controls accessible");
        [self.findBar dismiss];
        [self.window setContentSize:NSMakeSize(1160,760)];
        properties.onPlacement(NO);
        check(properties.hidden && text.textContainerOrigin.y == 42, "back to capsule");
        NSRange selection = [text.string rangeOfString:@"aa"];
        text.selectedRange = selection;
        NSMenuItem *find = [NSMenuItem new];
        find.tag = NSTextFinderActionShowFindInterface;
        [text performTextFinderAction:find];
        JMDFindBar *bar = self.findBar;
        check(!bar.hidden && [bar.input.stringValue isEqual:@"aa"], "prefill find");
        until(^BOOL{ return bar.count == 131; }, ^{
            [bar move:-1];
            check(bar.current == 130 && NSEqualRanges(bar.activeRange,[text.string rangeOfString:@"Aa"
                options:NSBackwardsSearch]), "wrap and locate beyond sparse index");
            [bar move:1];
            check(NSEqualRanges(bar.activeRange,selection) && NSEqualRanges(text.selectedRange,selection), "find preserves selection");
            [self toggleSource:nil];
            until(^BOOL{ return bar.count == 132; }, ^{
                check(self.window.onEscape() && bar.hidden && self.showingSource, "escape closes find first");
                [self checkDisk:url original:source next:next];
            });
        });
    }];
}

- (void)checkDisk:(NSURL *)url original:(NSString *)source next:(dispatch_block_t)next {
    NSRect viewport = self.text.visibleRect;
    check([@"# 外部一" writeToURL:url atomically:YES encoding:NSUTF8StringEncoding error:NULL], "atomic replacement");
    until(^BOOL{ return !self.notice.hidden; }, ^{
        check([self.sourceText isEqual:source] && NSEqualRects(viewport,self.text.visibleRect), "update leaves viewport unchanged");
        check(!NSIntersectsRect(self.notice.frame,self.text.enclosingScrollView.frame), "notice clears text");
        self.notice.onIgnore();
        check(self.notice.hidden && [self.sourceText isEqual:source], "ignore only this version");
        fixture(url.lastPathComponent,@"# 外部二");
        until(^BOOL{ return !self.notice.hidden; }, ^{
            self.notice.onDetails();
            until(^BOOL{ return self.comparison.ready; }, ^{
                check(!self.comparison.stale && self.comparison.sheet.sheetParent == self.window, "compare latest");
                fixture(url.lastPathComponent,@"# 外部三");
                until(^BOOL{ return self.comparison.stale; }, ^{
                    check([self.text.string isEqual:source], "stale diff retains local text");
                    [self.comparison refresh];
                    until(^BOOL{ return self.comparison.ready; }, ^{
                        check(!self.comparison.stale, "refresh comparison");
                        [self.comparison close];
                        check(!self.notice.hidden, "closing comparison retains notice");
                        self.notice.onUpdate();
                        [self afterLoads:^{
                            check(self.notice.hidden && self.tabURLs.count == 1 && self.showingSource &&
                                [self.text.string isEqual:@"# 外部三"], "explicit reload in same tab and mode");
                            [self checkMissing:url next:next];
                        }];
                    });
                });
            });
        });
    });
}

- (void)checkMissing:(NSURL *)url next:(dispatch_block_t)next {
    check([NSFileManager.defaultManager removeItemAtURL:url error:NULL], "remove test file");
    until(^BOOL{ return !self.notice.hidden; }, ^{
        self.notice.onUpdate();
        check(!self.pendingURL && [self.text.string isEqual:@"# 外部三"], "deleted file keeps last good text");
        fixture(url.lastPathComponent,@"# 外部三");
        until(^BOOL{ return self.notice.hidden; }, ^{
            [self showHome:nil];
            fixture(url.lastPathComponent,@"# 外部四");
            [self resumeDocument:nil];
            until(^BOOL{ return !self.notice.hidden; }, ^{
                check([self.text.string isEqual:@"# 外部三"], "recheck after resuming");
                [self checkUpdateRace:url next:next];
            });
        });
    });
}

- (void)checkUpdateRace:(NSURL *)url next:(dispatch_block_t)next {
    // A save between the user's click and the actual disk read must not
    // replace the current snapshot with a version the user never accepted.
    self.loads.suspended = YES;
    self.notice.onUpdate();
    check([self.pendingURL isEqual:url], "manual update queued");
    fixture(url.lastPathComponent,@"# 外部五");
    self.loads.suspended = NO;
    [self afterLoads:^{
        check(!self.pendingURL && !self.notice.hidden && [self.text.string isEqual:@"# 外部三"],
              "reject unconfirmed version");
        [self setPreference:@"multiTab" value:1];
        [self openURL:fixture(@"单独标签.md",@"# 独立标签")];
        [self afterLoads:^{
            check(self.notice.hidden && self.tabURLs.count == 2, "no prompt on unrelated tab");
            [self selectTab:0];
            check(!self.notice.hidden && [self.text.string isEqual:@"# 外部三"], "tab retains pending notice");
            [self setPreference:@"multiTab" value:0];
            next();
        }];
    }];
}

- (void)checkTypedCells:(NSString *)sample completion:(dispatch_block_t)next {
    NSURL *url = fixture(@"高级表格编辑.md",sample);
    [self openURL:url];
    [self afterLoads:^{
        JMDTextView *view = self.text;
        [self editInstant:nil];
        NSRange title = [sample rangeOfString:@"抽屉文档树"];
        check([view selectCellAt:title.location editing:NO] && [view runTable:JMDJumpToCell argument:@"1,1"],
              "select the first status field");
        check([view runTable:JMDSetTypedCell argument:@"已发布"] &&
              [view.string componentsSeparatedByString:@"已发布"].count == 3,
              "new option and value are written together");
        [view.undoManager undo];
        check([sample isEqual:view.string] && !self.dirty, "new option undo restores YAML and body");
        view.selectedRange = title;
        check([view runTable:JMDJumpToCell argument:@"1,3"] && ![view runTable:JMDSetTypedCell argument:@"2026-02-30"],
              "date editor rejects invalid calendar dates");
        check([view selectCellAt:view.selectedRange.location editing:YES] && self.window.attachedSheet &&
              !view.cellEditor, "native calendar opens instead of a raw input");
        [self.window endSheet:self.window.attachedSheet returnCode:NSAlertThirdButtonReturn];
        until(^BOOL{ return self.dirty && !self.window.attachedSheet; }, ^{
            check([view.string containsString:@"| UI |  | https://typora.io |"], "calendar clear keeps adjacent fields");
            [view.undoManager undo];
            view.selectedRange = title;
            check([view runTable:JMDJumpToCell argument:@"2,2"] &&
                  [view selectCellAt:view.selectedRange.location editing:YES] && self.window.attachedSheet,
                  "multi-select picker opens");
            [self.window endSheet:self.window.attachedSheet returnCode:NSAlertSecondButtonReturn];
            until(^BOOL{ return !self.window.attachedSheet; }, ^{
                check([sample isEqual:view.string] && !self.dirty && diskEquals(url,sample),
                      "cancelling picker preserves snapshot");
                check([view runTable:JMDJumpToCell argument:@"1,3"] &&
                      [view runTable:JMDColumnWidth argument:@"202"], "apply a saved width");
                check([view runTable:JMDMoveColumnTo argument:@"1"] &&
                      [view.string containsString:@"| 模块 | 更新日期 | 状态 | 特性标签 | 参考链接 |"],
                      "move a typed column");
                [view.undoManager undo];
                if (view.undoManager.canUndo) [view.undoManager undo];
                check([sample isEqual:view.string] && !self.dirty, "undo move and width preserves schema");
                [self setPreference:@"interactiveTables" value:NO];
                [self previewDocument:nil];
                [self afterLoads:^{
                    check(!view.markup.tables.firstObject.enhanced && [self.sourceText isEqual:sample],
                          "plain rendering ignores schema without deleting it");
                    [self editInstant:nil];
                    view.selectedRange = title;
                    check([view runTable:JMDJumpToCell argument:@"1,1"] &&
                          [view selectCellAt:view.selectedRange.location editing:YES] && view.cellEditor &&
                          [view finishCell:NO], "ordinary editing still works with the extension off");
                    [self.window makeFirstResponder:view];
                    next();
                }];
            });
        });
    }];
}

- (void)checkPrototypeTable:(dispatch_block_t)next {
    NSString *path = NSProcessInfo.processInfo.environment[@"JMD_TABLE_SAMPLE"];
    if (!path) { next(); return; }
    [self setPreference:@"interactiveTables" value:YES];
    [self openURL:[NSURL fileURLWithPath:path]];
    [self afterLoads:^{
        JMDTextView *view = self.text;
        JMDTable *table = view.markup.tables.firstObject;
        check(table.enhanced && table.columns == 5 && table.cells.count == 20, "prototype table");
        check(fabs(view.textContainer.containerSize.width-760)<2, "prototype text width");
        NSLayoutManager *layout = view.layoutManager;
        [layout ensureLayoutForTextContainer:view.textContainer];
        const CGFloat expected[] = {100,90,242,117,208};
        check(table.dividers.count == table.columns-1, "only interior table dividers");
        for (NSUInteger i=0;i<20;i++) {
            NSUInteger start = table.cells[i].rangeValue.location;
            NSParagraphStyle *paragraph = [view.textStorage attribute:NSParagraphStyleAttributeName atIndex:start effectiveRange:NULL];
            NSUInteger glyph = [layout glyphIndexForCharacterAtIndex:start];
            NSRect bounds = [layout boundsRectForTextBlock:paragraph.textBlocks.firstObject atIndex:glyph effectiveRange:NULL];
            check(fabs(NSWidth(bounds)-expected[i%5]) < 14 && NSHeight(bounds) < 41, "prototype column widths and single-line rows");
            if (i%5) {
                CGFloat x = table.dividers[i%5-1].doubleValue * view.textContainer.containerSize.width;
                check(fabs(x-NSMinX(bounds)) < 4, "header and body share column boundaries");
            }
            if (i < 5) check([view.textStorage attribute:JMDTableIcon atIndex:start effectiveRange:NULL] != nil, "type icon");
        }
        NSUInteger url = table.cells[9].rangeValue.location;
        NSRect line = [layout lineFragmentRectForGlyphAtIndex:[layout glyphIndexForCharacterAtIndex:url] effectiveRange:NULL];
        NSPoint point = [view convertPoint:NSMakePoint(view.textContainerOrigin.x+NSMinX(line)-16,
            view.textContainerOrigin.y+NSMidY(line)) toView:nil];
        self.inspectingTable = YES;
        [view mouseDown:[NSEvent mouseEventWithType:NSEventTypeLeftMouseDown location:point modifierFlags:0
            timestamp:0 windowNumber:self.window.windowNumber context:nil eventNumber:1 clickCount:1 pressure:.5]];
        check(self.hitURL, "table URL icon uses reader delegate");
        self.inspectingTable = NO;
        NSRange tags = [view.string rangeOfString:@"Notion风, YAML隐藏, P0"];
        check(tags.location != NSNotFound, "tag separators stay searchable");
        view.selectedRange = tags;
        [self.window setContentSize:NSMakeSize(400,650)];
        [layout ensureLayoutForTextContainer:view.textContainer];
        [self.window setContentSize:NSMakeSize(1160,760)];
        check(NSEqualRanges(view.selectedRange,tags), "table resize preserves selection");
        [self toggleSource:nil];
        check([[view.string substringWithRange:view.selectedRange] isEqual:@"Notion风, YAML隐藏, P0"], "source excludes tag padding");
        [self toggleSource:nil];
        check(NSEqualRanges(view.selectedRange,tags), "tag selection restores");
        [self checkTypedCells:self.sourceText completion:next];
    }];
}

- (void)checkMarkdown:(NSURL *)first second:(NSURL *)second html:(NSURL *)html {
    [self setPreference:@"interactiveTables" value:YES];
    NSString *source = @"---\r\nlitemark_tables:\r\n  0:\r\n    columns: {结果: {type: single_select, width: 184}}\r\n---\r\n"
        @"# 批注 🧭\r\n\r\n| 名称 | 结果 | 数值 |\r\n|:--|:--:|--:|\r\n"
        @"| **甲🧭** | [定位](#目标) | 42 |\r\n| 乙 | ~~取消~~ | 7 |\r\n\r\n"
        @"- [x] 完成\r\n- [ ] 等待\r\n\r\n"
        @"~~~javascript\r\n  const n = 42;\r\n~~~\r\n\r\n"
        @"![图案](a%20b.png)\r\n\r\n![不可用](missing.png)\r\n\r\n"
        @"行内 $E=mc^2$ \r\n\r\n$$\r\n\\frac{1}{3}\r\n$$\r\n\r\n"
        @"~~~mermaid\r\nflowchart LR\r\nA[采样] --> B[复核]\r\n~~~\r\n\r\n"
        @"[下一篇](另一篇.markdown) [不安全](javascript:foo)\r\n\r\n## 目标\r\n";
    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL pixelsWide:720
        pixelsHigh:180 bitsPerSample:8 samplesPerPixel:3 hasAlpha:NO isPlanar:NO
        colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:0 bitsPerPixel:0];
    memset(rep.bitmapData, 128, rep.bytesPerRow * rep.pixelsHigh);
    check([[rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}]
        writeToURL:[directory URLByAppendingPathComponent:@"a b.png"] atomically:YES], "temporary image");
    NSURL *url = fixture(@"排版.md",source);
    [self openURL:url];
    [self afterLoads:^{
        check([self.window.title isEqual:url.lastPathComponent], "open markup fixture");
        [self checkDecoded:source completion:^{
            [self afterLoads:^{
                check([self.window.title isEqual:second.lastPathComponent], "open linked Markdown in same window");
                [self openURL:first];
                [self.window close];
                [self afterLoads:^{
                    check(!self.window && !self.text && !self.sourceText.length, "release on close");
                    checkWindows(html, first, second);
                }];
            }];
        }];
    }];
}

- (void)checkDecoded:(NSString *)source completion:(dispatch_block_t)next {
    JMDTextView *view = self.text;
    NSUInteger marker = [view.string rangeOfString:@"图案"].location;
    check(marker != NSNotFound && marker > 0, "image alt");
    NSTextAttachment *image = [view.textStorage attribute:NSAttachmentAttributeName atIndex:marker-1 effectiveRange:NULL];
    if (!image) {
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 25*NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
            [self checkDecoded:source completion:next];
        });
        return;
    }
    check([view.string containsString:@"▧不可用"] && [view.string containsString:@"☑"] &&
          [view.string containsString:@"☐"], "missing image and tasks");
    check(view.markup.tables.count == 1 && view.markup.blocks.count == 1, "typed elements");
    JMDTable *table = view.markup.tables.firstObject;
    check(table.columns == 3 && table.cells.count == 9, "table dimensions");
    check(table.kinds[1].integerValue == 1 && table.widths[1].integerValue == 184, "typed column metadata");
    check(view.markup.figures.count == 3, "math and Mermaid projections");
    [self.window setContentSize:NSMakeSize(420,650)];
    for (JMDFigure *figure in view.markup.figures) {
        NSTextAttachment *drawing = [view.textStorage attribute:NSAttachmentAttributeName
            atIndex:figure.range.location effectiveRange:NULL];
        NSSize size = drawing.attachmentCell.cellSize;
        check(size.width > 8 && size.height > 8 && size.width <= view.textContainer.containerSize.width,
              "vector attachment fits narrow window");
    }
    image = [view.textStorage attribute:NSAttachmentAttributeName atIndex:marker-1 effectiveRange:NULL];
    check(image && image.attachmentCell.cellSize.width <= view.textContainer.containerSize.width, "image fits narrow window");
    [self.window setContentSize:NSMakeSize(1160,760)];
    [self setPreference:@"palette" value:8];
    check([view.textStorage attribute:NSAttachmentAttributeName atIndex:marker-1 effectiveRange:NULL] != nil,
          "attachment survives theme change");
    NSParagraphStyle *number = [view.textStorage attribute:NSParagraphStyleAttributeName
        atIndex:table.cells[5].rangeValue.location effectiveRange:NULL];
    check(number.alignment == NSTextAlignmentRight && number.textBlocks.count == 1, "table style after palette change");
    check([view.textStorage attribute:NSStrikethroughStyleAttributeName atIndex:[view.string rangeOfString:@"取消"].location
        effectiveRange:NULL] != nil, "strikethrough");
    NSPasteboard *board = [NSPasteboard pasteboardWithUniqueName];
    view.selectedRange = NSUnionRange(table.cells.firstObject.rangeValue,table.cells.lastObject.rangeValue);
    check([view writeSelectionToPasteboard:board types:view.writablePasteboardTypes]
        && [[board stringForType:NSPasteboardTypeString] isEqual:@"名称\t结果\t数值\n甲🧭\t定位\t42\n乙\t取消\t7\n"],
        "copy as tab-separated cells");
    JMDCodeBlock *code = view.markup.blocks.firstObject;
    NSColor *keyword = [view.textStorage attribute:NSForegroundColorAttributeName
        atIndex:[view.string rangeOfString:@"const"].location effectiveRange:NULL];
    check(![keyword isEqual:self.style.foreground], "syntax colour");
    check([view copyCodeAt:code.range.location to:board] &&
          [[board stringForType:NSPasteboardTypeString] isEqual:@"  const n = 42;\r\n"], "copy code without fences");
    JMDTableViewer *viewer = [view.markup viewerForTable:table text:view.string];
    [viewer showInWindow:self.window];
    NSTableView *grid = viewer.grid;
    check(grid.numberOfColumns == 3 && grid.numberOfRows == 2 && grid.tableColumns[1].width == 184,
          "table inspector dimensions");
    grid.sortDescriptors = @[grid.tableColumns[2].sortDescriptorPrototype];
    [grid selectRowIndexes:[NSIndexSet indexSetWithIndex:0] byExtendingSelection:NO];
    check([viewer copySelectionToPasteboard:board] &&
          [[board stringForType:NSPasteboardTypeString] isEqual:@"乙\t取消\t7"], "table inspector numeric order");
    viewer.search.stringValue = @"甲";
    [viewer.search sendAction:viewer.search.action to:viewer.search.target];
    check(grid.numberOfRows == 1 && grid.numberOfSelectedRows == 0, "table search keeps row identities");
    [viewer close:nil];
    for (JMDFigure *figure in view.markup.figures) {
        check([view.textStorage attribute:NSAttachmentAttributeName atIndex:figure.range.location effectiveRange:NULL] != nil,
              "vector attachment survives theme change");
        view.selectedRange = figure.range;
        NSString *plain = [figure.source stringByTrimmingCharactersInSet:NSCharacterSet.newlineCharacterSet];
        [board clearContents];
        check([view writeSelectionToPasteboard:board types:view.writablePasteboardTypes] &&
              [[board stringForType:NSPasteboardTypeString] isEqual:plain], "copy typeset source");
        [self toggleSource:nil];
        NSString *raw = figure.kind == JMDMermaid ?
            [NSString stringWithFormat:@"~~~mermaid\r\n%@~~~",figure.source] : figure.source;
        check(NSEqualRanges(view.selectedRange,[source rangeOfString:raw]), "attachment selection in source");
        [self toggleSource:nil];
        check(NSEqualRanges(view.selectedRange,figure.range), "attachment selection restored");
    }
    [board releaseGlobally];
    for (NSString *word in @[@"甲🧭",@"定位",@"const",@"图案"]) {
        NSRange where = [view.string rangeOfString:word];
        view.selectedRange = where;
        [self toggleSource:nil];
        check([view.string isEqual:source] && NSEqualRanges(view.selectedRange,[source rangeOfString:word]),
              "mapped selection in rich content");
        [self toggleSource:nil];
        check(NSEqualRanges(view.selectedRange,where), "mapped selection back to reading");
    }
    void (^click)(NSString *) = ^(NSString *label) {
        NSUInteger i = [view.string rangeOfString:label].location;
        id link = [view.textStorage attribute:NSLinkAttributeName atIndex:i effectiveRange:NULL];
        check(link && [self textView:view clickedOnLink:link atIndex:i], "link dispatch");
    };
    click(@"定位");
    check(view.selectedRange.location == [view.string rangeOfString:@"目标"].location, "internal heading link");
    NSUInteger before = self.errors;
    click(@"不安全");
    check(self.errors == before+1 && !self.pendingURL && [self.sourceText isEqual:source], "unsupported link preserved");
    click(@"下一篇");
    next();
}

- (void)checkWorkspace:(NSURL *)first second:(NSURL *)second html:(NSURL *)html {
    JMDWorkspace *tree = self.workspace;
    CGFloat width = self.text.textContainer.containerSize.width, y = NSMinY(self.text.visibleRect);
    void (^show)(void) = tree.onReady;
    __weak JMDWorkspace *weakTree = tree;
    tree.onReady = ^{
        JMDWorkspace *sidebar = weakTree;
        sidebar.onReady = show;
        show();
        check(!sidebar.hidden && sidebar.fileCount == 2 && sidebar.tree.selectedRow >= 0, "workspace Markdown only");
        sidebar.onResize(450);
        [self toggleTree:nil];
        check(sidebar.hidden, "collapse workspace");
        [self toggleTree:nil];
        check(width == self.text.textContainer.containerSize.width && fabs(NSMinY(self.text.visibleRect) - y) < 1,
              "tree width and visibility do not reflow the page");
        sidebar.search.stringValue = @"另一";
        [sidebar.search sendAction:sidebar.search.action to:sidebar.search.target];
        check(sidebar.tree.numberOfRows == 1, "workspace filter");
        [sidebar.tree selectRowIndexes:[NSIndexSet indexSetWithIndex:0] byExtendingSelection:NO];
        [sidebar.tree sendAction:sidebar.tree.action to:sidebar.tree.target];
        [self afterLoads:^{
            check([self.window.title isEqual:second.lastPathComponent], "workspace document switch");
            [self.window setContentSize:NSMakeSize(420, 500)];
            check(self.status.hidden && NSWidth(sidebar.frame) <= 376, "narrow drawer");
            [self openURL:first];
            [self afterLoads:^{
                check(sidebar.hidden && !self.pendingURL, "dismiss drawer on narrow switch");
                check(!self.status.hidden && NSMaxY(self.status.frame) <= NSMinY(self.text.enclosingScrollView.frame),
                      "narrow counter clears text");
                [self.window setContentSize:NSMakeSize(1160, 760)];
                [self checkPrototypeTable:^{
                    [self checkReadingTools:^{
                        [self checkDrafts:^{
                            [self checkCommands:^{
                                [self checkInstant:^{
                                    [self checkEditing:^{ [self checkMarkdown:first second:second html:html]; }];
                                }];
                            }];
                        }];
                    }];
                }];
            }];
        }];
    };
    [tree loadFolder:directory];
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
    check(!self.home && !self.window, "direct open skips home");
    [self afterLoads:^{
        check(self.errors == 0 && [self.window.title isEqual:first.lastPathComponent], "first title");
        check([self.sourceText isEqual:source], "original source");
        checkAppearance(self);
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
                    // A new reader and defaults object cannot share the
                    // previous Rust tab's in-memory history.
                    NSUserDefaults *store = [[NSUserDefaults alloc] initWithSuiteName:suite];
                    JMDReader *fresh = [[JMDReader alloc] initWithDefaults:store];
                    [fresh openURL:first];
                    until(^BOOL{ return fresh.window && !fresh.pendingURL; }, ^{
                        check(fabs(NSMinY(fresh.text.visibleRect) - anchor) < 50,
                              "persistent viewport uses the source anchor");
                        [fresh.window close];
                        [fresh clearPositions];
                        check(![store objectForKey:@"readingPositionsV1"], "clear reading positions");
                        [self.window makeKeyAndOrderFront:nil];
                        [self checkWorkspace:first second:second html:html];
                    });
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
        [JMDCheckpoint setDirectoryForTesting:[directory URLByAppendingPathComponent:@"Recovery"]];
        [NSApplication sharedApplication];
        suite = [@"app.justmd.test." stringByAppendingString:NSUUID.UUID.UUIDString];
        NSUserDefaults *defaults = [[NSUserDefaults alloc] initWithSuiteName:suite];
        __attribute__((objc_precise_lifetime)) CheckReader *reader = [[CheckReader alloc] initWithDefaults:defaults];
        NSApp.delegate = reader;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 55 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
            finish("timeout");
        });
        [NSApp run];
        finish("unexpected event loop exit");
    }
}
