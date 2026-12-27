#import "Reader.h"
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

// The Rust session owns the original source. All callbacks are synchronous and
// borrow UTF-8 only until they return. A failed open returns a null session.
typedef struct JMDSession JMDSession;
typedef void (*TextCallback)(void *, const uint8_t *, size_t);
extern JMDSession *jmd_open(const char *, void *,
    void (*)(void *, const uint8_t *, size_t, uint32_t), TextCallback);
extern void jmd_source(const JMDSession *, void *, TextCallback);
extern void jmd_close(JMDSession *);

@interface JMDDocument : NSObject
@property(nonatomic) JMDSession *session;
@property(nonatomic, strong) NSMutableAttributedString *body;
@property(nonatomic, strong) NSString *error;
@end

@implementation JMDDocument
- (void)dealloc { jmd_close(_session); }
@end

static NSDictionary *attributes(uint32_t flags) {
    // Accessed only on the serial load queue.
    static NSDictionary *styles[256];
    if (styles[flags]) return styles[flags];
    unsigned heading = flags & 7;
    CGFloat sizes[] = {16, 31, 24, 20, 18, 16, 15};
    CGFloat size = sizes[heading];
    NSFontWeight weight = heading || (flags & 8) ? NSFontWeightSemibold : NSFontWeightRegular;
    NSFont *font = flags & 32 ? [NSFont monospacedSystemFontOfSize:14 weight:weight]
                              : [NSFont systemFontOfSize:size weight:weight];
    NSMutableParagraphStyle *p = [NSMutableParagraphStyle new];
    p.minimumLineHeight = size * (heading ? 1.3 : 1.65);
    p.paragraphSpacingBefore = heading > 1 ? 14 : 0;
    p.paragraphSpacing = heading == 1 ? 18 : (flags & 32) ? 2 : 9;
    if (flags & 64) p.firstLineHeadIndent = p.headIndent = 18;
    NSColor *color = flags & 128 ? NSColor.linkColor :
                     flags & 64 ? NSColor.secondaryLabelColor : NSColor.labelColor;
    return styles[flags] = @{NSFontAttributeName: font, NSParagraphStyleAttributeName: p,
        NSForegroundColorAttributeName: color, NSObliquenessAttributeName: @(flags & 16 ? .2 : 0)};
}

static NSString *string(const uint8_t *bytes, size_t len) {
    return [[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding];
}

static void append(void *ctx, const uint8_t *bytes, size_t len, uint32_t flags) {
    JMDDocument *doc = (__bridge JMDDocument *)ctx;
    [doc.body appendAttributedString:[[NSAttributedString alloc] initWithString:string(bytes, len)
        attributes:attributes(flags)]];
}

static void fail(void *ctx, const uint8_t *bytes, size_t len) {
    ((__bridge JMDDocument *)ctx).error = string(bytes, len);
}

static void copyText(void *ctx, const uint8_t *bytes, size_t len) {
    [(__bridge NSMutableString *)ctx appendString:string(bytes, len)];
}

@implementation JMDReader {
    JMDDocument *_active;
    NSUInteger _generation;
}

- (instancetype)init {
    if ((self = [super init])) {
        _loads = [NSOperationQueue new];
        _loads.maxConcurrentOperationCount = 1;
        _loads.qualityOfService = NSQualityOfServiceUserInitiated;
    }
    return self;
}

- (void)openURL:(NSURL *)url {
    NSUInteger generation = ++_generation;
    [_loads cancelAllOperations];
    if (!url.isFileURL || !url.fileSystemRepresentation) {
        [self showError:@"请选择本地 Markdown 文件。"];
        return;
    }
    __weak JMDReader *weakSelf = self;
    [_loads addOperationWithBlock:^{
        @autoreleasepool {
            JMDDocument *doc = [JMDDocument new];
            doc.body = [NSMutableAttributedString new];
            [doc.body beginEditing];
            doc.session = jmd_open(url.fileSystemRepresentation, (__bridge void *)doc, append, fail);
            [doc.body endEditing];
            dispatch_async(dispatch_get_main_queue(), ^{
                JMDReader *reader = weakSelf;
                if (!reader || reader->_generation != generation) return;
                if (!doc.session) {
                    [reader showError:doc.error];
                    return;
                }
                [reader display:doc url:url];
            });
        }
    }];
}

- (void)display:(JMDDocument *)doc url:(NSURL *)url {
    if (!_window) {
        _window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 960, 700)
            styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
                NSWindowStyleMaskResizable | NSWindowStyleMaskMiniaturizable
            backing:NSBackingStoreBuffered defer:NO];
        _window.releasedWhenClosed = NO;
        _window.restorable = NO;
        _window.minSize = NSMakeSize(360, 340);
        _window.delegate = self;
        [_window center];
        NSScrollView *scroll = [NSTextView scrollableTextView];
        _text = scroll.documentView;
        _text.editable = NO;
        _text.selectable = YES;
        _text.usesFindBar = YES;
        _text.automaticLinkDetectionEnabled = NO;
        _text.textContainer.lineFragmentPadding = 0;
        _window.contentView = scroll;
        [self updateInsets];
    }
    _active = doc;
    [_text.textStorage setAttributedString:doc.body];
    doc.body = nil;
    _text.selectedRange = NSMakeRange(0, 0);
    [_text scrollToBeginningOfDocument:nil];
    _window.title = url.lastPathComponent;
    [_window makeFirstResponder:_text];
    [_window makeKeyAndOrderFront:nil];
}

- (void)updateInsets {
    CGFloat width = _window.contentView.bounds.size.width;
    _text.textContainerInset = NSMakeSize(MAX(22, (width - 740) / 2), 30);
}
- (void)windowDidResize:(NSNotification *)note { [self updateInsets]; }
- (void)windowWillClose:(NSNotification *)note {
    ++_generation;
    [_loads cancelAllOperations];
    _active = nil;
    _text = nil;
    _window = nil;
}
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)app { return YES; }

- (NSString *)sourceText {
    NSMutableString *source = [NSMutableString new];
    if (_active) jmd_source(_active.session, (__bridge void *)source, copyText);
    return source;
}
- (void)copySource:(id)sender {
    if (!_active) return;
    [NSPasteboard.generalPasteboard clearContents];
    [NSPasteboard.generalPasteboard setString:self.sourceText forType:NSPasteboardTypeString];
}

- (void)showError:(NSString *)message {
    NSAlert *alert = [NSAlert new];
    alert.messageText = @"无法打开文档";
    alert.informativeText = message;
    if (_window) [alert beginSheetModalForWindow:_window completionHandler:nil];
    else {
        [alert runModal];
        [NSApp terminate:nil];
    }
}

- (void)choose:(id)sender {
    NSOpenPanel *panel = [NSOpenPanel openPanel];
    panel.allowedContentTypes = @[[UTType typeWithFilenameExtension:@"md"],
                                  [UTType typeWithFilenameExtension:@"markdown"]];
    if ([panel runModal] == NSModalResponseOK) [self openURL:panel.URL];
    else if (!_window && !_generation) [NSApp terminate:nil];
}

- (void)application:(NSApplication *)app openURLs:(NSArray<NSURL *> *)urls {
    for (NSURL *url in urls) {
        NSString *ext = url.pathExtension.lowercaseString;
        if (url.isFileURL && ([ext isEqual:@"md"] || [ext isEqual:@"markdown"])) {
            [self openURL:url];
            return;
        }
    }
    if (urls.count) [self openURL:urls.firstObject];
}

- (void)applicationDidFinishLaunching:(NSNotification *)note {
    // A file delivered by Finder before launch completion takes precedence.
    if (_generation) return;
    NSArray<NSString *> *args = NSProcessInfo.processInfo.arguments;
    NSMutableArray *urls = [NSMutableArray array];
    for (NSUInteger i = 1; i < args.count; ++i) {
        if (![args[i] hasPrefix:@"-"]) [urls addObject:[NSURL fileURLWithPath:args[i]]];
    }
    if (urls.count) [self application:NSApp openURLs:urls];
    else [self choose:nil];
}
@end
