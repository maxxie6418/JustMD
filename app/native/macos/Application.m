#import "Reader.h"
#import "Recovery.h"
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

@implementation JMDApplication {
    NSMutableArray<JMDReader *> *_windows;
    NSUserDefaults *_defaults;
    BOOL _receivedFiles, _reviewingQuit, _approvedQuit;
}

- (instancetype)init {
    return [self initWithDefaults:NSUserDefaults.standardUserDefaults];
}
- (instancetype)initWithDefaults:(NSUserDefaults *)defaults {
    if ((self = [super init])) {
        _defaults = defaults;
        _windows = [NSMutableArray array];
    }
    return self;
}
- (NSArray *)readers { return _windows.copy; }

- (JMDReader *)current {
    for (JMDReader *reader in _windows) {
        if (reader.window && reader.window == NSApp.mainWindow) return reader;
    }
    return _windows.lastObject;
}

- (JMDReader *)newReader {
    JMDReader *reader = [[JMDReader alloc] initWithDefaults:_defaults];
    [_windows addObject:reader];
    __weak JMDApplication *owner = self;
    reader.didClose = ^(JMDReader *closed) {
        JMDApplication *app = owner;
        if (!app) return;
        [app->_windows removeObject:closed];
        if (!app->_windows.count) [NSApp terminate:nil];
    };
    return reader;
}

// A repeated Finder request focuses its owner, including background tabs.
- (void)open:(NSURL *)url replacing:(JMDReader *)target {
    for (JMDReader *other in _windows) {
        if ([other activateURL:url]) return;
    }
    [(target ?: self.newReader) openURL:url];
}

- (void)openFiles:(NSArray<NSURL *> *)urls from:(JMDReader *)target {
    // Keep the current document on a single-mode drop. Multiple files in
    // tab mode share a window even before the first load completes.
    if (target && !target.home && !target.multiple) target = nil;
    BOOL accepted = NO;
    for (NSURL *url in urls) {
        NSString *ext = url.pathExtension.lowercaseString;
        if (url.isFileURL && ([ext isEqual:@"md"] || [ext isEqual:@"markdown"])) {
            [self open:url replacing:target];
            if (!target && self.current.multiple) target = self.current;
            if (!target.multiple) target = nil;
            accepted = YES;
        }
    }
    if (!accepted) [(self.current ?: self.newReader) showError:@"请选择本地 Markdown 文件。"];
}

- (void)application:(NSApplication *)app openURLs:(NSArray<NSURL *> *)urls {
    if (!urls.count) return;
    _receivedFiles = YES;
    [self openFiles:urls from:self.current];
}

- (void)pickReplacing:(JMDReader *)target {
    NSOpenPanel *panel = [NSOpenPanel openPanel];
    panel.allowedContentTypes = @[[UTType typeWithFilenameExtension:@"md"],
                                  [UTType typeWithFilenameExtension:@"markdown"]];
    panel.allowsMultipleSelection = !target || target.multiple;
    if ([panel runModal] == NSModalResponseOK) {
        for (NSURL *url in panel.URLs) [self open:url replacing:target];
    } else if (!_windows.count) [NSApp terminate:nil];
}

- (void)newDocument:(id)sender { [(self.current ?: self.newReader) newDocument:sender]; }
- (void)recoverDocuments:(id)sender { [(self.current ?: self.newReader) recoverDocuments:sender]; }
- (void)choose:(id)sender { [self pickReplacing:self.current]; }
- (void)showHome:(id)sender { [self.current showHome:nil]; }
- (void)toggleAppearance:(id)sender { [self.current toggleAppearance:nil]; }
- (void)closeCurrent:(id)sender {
    JMDReader *reader = self.current;
    if (!reader.home && reader.multiple) [reader closeTab:reader.currentIndex];
    else [reader.window performClose:nil];
}
- (void)cycleTabs:(NSMenuItem *)sender {
    JMDReader *reader = self.current;
    if (reader.home) { [reader resumeDocument:nil]; return; }
    NSUInteger n = reader.tabURLs.count;
    if (n && reader.multiple) [reader selectTab:(reader.currentIndex+n+sender.tag)%n];
}
- (void)openInNewWindow:(id)sender { [self pickReplacing:nil]; }
- (void)saveDocument:(id)sender { [self.current saveDocument:sender]; }
- (void)saveDocumentAs:(id)sender { [self.current saveDocumentAs:sender]; }
- (void)exportDocument:(id)sender { [self.current exportDocument:sender]; }
- (void)copySource:(id)sender { [self.current copySource:sender]; }
- (void)copyCode:(id)sender { [self.current copyCode:sender]; }
- (void)find:(id)sender { [self.current find:sender]; }
- (void)toggleSource:(id)sender { [self.current toggleSource:sender]; }
- (void)toggleEditor:(id)sender { [self.current toggleEditor:sender]; }
- (void)editInstant:(id)sender { [self.current editInstant:sender]; }
- (void)editSource:(id)sender { [self.current editSource:sender]; }
- (void)formatMarkdown:(id)sender { [self.current formatMarkdown:sender]; }
- (void)chooseToolbar:(id)sender { [self.current chooseToolbar:sender]; }
- (void)previewDocument:(id)sender { [self.current previewDocument:sender]; }
- (void)toggleOutline:(id)sender { [self.current toggleOutline:sender]; }

- (void)chooseFolder:(id)sender { [self.current chooseFolder:sender]; }
- (void)toggleTree:(id)sender { [self.current toggleTree:sender]; }
- (void)toggleFocus:(id)sender { [self.current toggleFocus:sender]; }
- (void)adjustSize:(id)sender { [self.current adjustSize:sender]; }

- (NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication *)app {
    if (_approvedQuit) return NSTerminateNow;
    if (_reviewingQuit) return NSTerminateCancel;
    BOOL needsReview = NO;
    for (JMDReader *reader in _windows) {
        if (reader.text.cellEditor && ![reader.text finishCell:YES]) return NSTerminateCancel;
        if (reader.saving || reader.text.hasMarkedText || reader.window.attachedSheet) return NSTerminateCancel;
        if (reader.hasChanges) needsReview = YES;
    }
    if (!needsReview) return NSTerminateNow;
    // AppKit can enter a nested run loop for NSTerminateLater. If a close
    // originated on the main queue, that blocks our write completions. Let
    // this event unwind, then retry exactly once with the reviewed windows.
    _reviewingQuit = YES;
    NSArray *windows = self.readers;
    dispatch_async(dispatch_get_main_queue(), ^{
        [JMDReader reviewReaders:windows keepingCurrent:NO completion:^(BOOL ok) {
            self->_reviewingQuit = NO;
            if (!ok || ![windows isEqual:self.readers]) return;
            self->_approvedQuit = YES;
            [app terminate:nil];
            self->_approvedQuit = NO;
        }];
    });
    return NSTerminateCancel;
}

- (void)applicationWillTerminate:(NSNotification *)note {
    for (JMDReader *reader in self.readers) [reader rememberPosition];
    // "Don't Save" is provisional until all windows have approved quitting.
    if (_approvedQuit) for (JMDReader *reader in self.readers) [reader clearApprovedDrafts];
    [JMDCheckpoint flush];
}

- (void)applicationDidFinishLaunching:(NSNotification *)note {
    if (_receivedFiles) return;
    NSArray<NSString *> *args = NSProcessInfo.processInfo.arguments;
    NSMutableArray *urls = [NSMutableArray array];
    for (NSUInteger i = 1; i < args.count; ++i) {
        if (![args[i] hasPrefix:@"-"]) [urls addObject:[NSURL fileURLWithPath:args[i]]];
    }
    if (urls.count) [self application:NSApp openURLs:urls];
    else [self.newReader showHome:nil];
}
@end
