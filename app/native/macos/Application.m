#import "Reader.h"
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

@implementation JMDApplication {
    NSMutableArray<JMDReader *> *_windows;
    BOOL _receivedFiles;
}

- (instancetype)init {
    if ((self = [super init])) _windows = [NSMutableArray array];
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
    JMDReader *reader = [JMDReader new];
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

// External requests open distinct windows. A repeated Finder request focuses
// its existing owner, including when that document is still being loaded.
- (void)open:(NSURL *)url replacing:(JMDReader *)target {
    NSURL *key = url.URLByStandardizingPath.URLByResolvingSymlinksInPath;
    for (JMDReader *other in _windows) {
        NSURL *current = other.pendingURL ?: other.window.representedURL;
        if ([current.URLByStandardizingPath.URLByResolvingSymlinksInPath isEqual:key]) {
            if (other.window.miniaturized) [other.window deminiaturize:nil];
            [other.window makeKeyAndOrderFront:nil];
            return;
        }
    }
    [(target ?: self.newReader) openURL:url];
}

- (void)application:(NSApplication *)app openURLs:(NSArray<NSURL *> *)urls {
    if (!urls.count) return;
    _receivedFiles = YES;
    BOOL accepted = NO;
    for (NSURL *url in urls) {
        NSString *ext = url.pathExtension.lowercaseString;
        if (url.isFileURL && ([ext isEqual:@"md"] || [ext isEqual:@"markdown"])) {
            [self open:url replacing:nil];
            accepted = YES;
        }
    }
    if (!accepted) [(self.current ?: self.newReader) showError:@"请选择本地 Markdown 文件。"];
}

- (void)pickReplacing:(JMDReader *)target {
    NSOpenPanel *panel = [NSOpenPanel openPanel];
    panel.allowedContentTypes = @[[UTType typeWithFilenameExtension:@"md"],
                                  [UTType typeWithFilenameExtension:@"markdown"]];
    panel.allowsMultipleSelection = !target;
    if ([panel runModal] == NSModalResponseOK) {
        for (NSURL *url in panel.URLs) [self open:url replacing:target];
    } else if (!_windows.count) [NSApp terminate:nil];
}

- (void)choose:(id)sender { [self pickReplacing:self.current]; }
- (void)openInNewWindow:(id)sender { [self pickReplacing:nil]; }
- (void)copySource:(id)sender { [self.current copySource:sender]; }
- (void)copyCode:(id)sender { [self.current copyCode:sender]; }
- (void)toggleSource:(id)sender { [self.current toggleSource:sender]; }
- (void)toggleOutline:(id)sender { [self.current toggleOutline:sender]; }

- (void)chooseFolder:(id)sender { [self.current chooseFolder:sender]; }
- (void)toggleTree:(id)sender { [self.current toggleTree:sender]; }
- (void)toggleFocus:(id)sender { [self.current toggleFocus:sender]; }
- (void)adjustSize:(id)sender { [self.current adjustSize:sender]; }

- (void)applicationDidFinishLaunching:(NSNotification *)note {
    if (_receivedFiles) return;
    NSArray<NSString *> *args = NSProcessInfo.processInfo.arguments;
    NSMutableArray *urls = [NSMutableArray array];
    for (NSUInteger i = 1; i < args.count; ++i) {
        if (![args[i] hasPrefix:@"-"]) [urls addObject:[NSURL fileURLWithPath:args[i]]];
    }
    if (urls.count) [self application:NSApp openURLs:urls];
    else [self openInNewWindow:nil];
}
@end
