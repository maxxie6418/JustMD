#import <Cocoa/Cocoa.h>

extern bool read_runs(const char *, void *, void (*)(void *, const uint8_t *, size_t, uint32_t));

static void mark(const char *stage) {
    if (getenv("JUSTMD_PROBE")) fprintf(stderr, "PROBE %s\n", stage);
}

static NSDictionary *attributes(uint32_t flags) {
    static NSDictionary *cache[256];
    if (cache[flags]) return cache[flags];
    unsigned heading = flags & 7;
    CGFloat sizes[] = {15,29,22,17,16,15,14};
    CGFloat size = sizes[heading];
    NSFontWeight weight = heading || (flags & 8) ? NSFontWeightSemibold : NSFontWeightRegular;
    NSFont *font = flags & 32 ? [NSFont monospacedSystemFontOfSize:14 weight:weight]
                              : [NSFont systemFontOfSize:size weight:weight];
    NSMutableParagraphStyle *p = [NSMutableParagraphStyle new];
    p.minimumLineHeight = size * (heading ? 1.35 : 1.75);
    p.paragraphSpacing = heading == 1 ? 18 : 10;
    p.paragraphSpacingBefore = heading > 1 ? 14 : 0;
    if (flags & 64) p.headIndent = p.firstLineHeadIndent = 18;
    NSColor *color = flags & 128 ? NSColor.linkColor :
                     flags & 64 ? NSColor.secondaryLabelColor : NSColor.labelColor;
    return cache[flags] = @{NSFontAttributeName:font, NSParagraphStyleAttributeName:p,
                            NSForegroundColorAttributeName:color, NSObliquenessAttributeName:@(flags & 16 ? .2 : 0)};
}

static void append(void *ctx, const uint8_t *bytes, size_t len, uint32_t flags) {
    NSMutableAttributedString *body = (__bridge NSMutableAttributedString *)ctx;
    NSString *s = [[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding];
    [body appendAttributedString:[[NSAttributedString alloc] initWithString:s attributes:attributes(flags)]];
}

@interface Reader : NSObject <NSApplicationDelegate, NSWindowDelegate>
@property(strong) NSWindow *window;
@property(strong) NSTextView *text;
@end

@implementation Reader
- (void)windowDidResize:(NSNotification *)note { [self updateInset]; }
- (void)updateInset {
    CGFloat width = self.window.contentView.bounds.size.width;
    self.text.textContainerInset = NSMakeSize(MAX(19, (width - 770)/2), 28);
}

- (void)openURL:(NSURL *)url {
    mark("request");
    NSMutableAttributedString *body = [NSMutableAttributedString new];
    if (!url.isFileURL || !read_runs(url.fileSystemRepresentation, (__bridge void *)body, append)) {
        NSAlert *alert = [NSAlert new];
        alert.messageText = @"无法打开文档";
        alert.informativeText = @"请选择可读取的 UTF-8 Markdown 文件，实验版上限为 2 MiB。";
        [alert runModal];
        if (!self.window) [NSApp terminate:nil];
        return;
    }
    mark("response");
    if (!self.window) {
        self.window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,1000,700)
            styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskResizable|NSWindowStyleMaskMiniaturizable
            backing:NSBackingStoreBuffered defer:NO];
        self.window.releasedWhenClosed = NO;
        self.window.minSize = NSMakeSize(360,340);
        self.window.delegate = self;
        [self.window center];
        NSScrollView *scroll = [NSTextView scrollableTextView];
        scroll.hasVerticalScroller = YES;
        self.window.contentView = scroll;
        self.text = (NSTextView *)scroll.documentView;
        self.text.editable = NO;
        self.text.layoutManager.allowsNonContiguousLayout = !getenv("JUSTMD_FULL_LAYOUT");
        self.text.selectable = YES;
        self.text.usesFindBar = YES;
        [self updateInset];
    }
    self.window.title = url.lastPathComponent;
    [self.text.textStorage setAttributedString:body];
    [self.text scrollPoint:NSZeroPoint];
    [self.window.contentView layoutSubtreeIfNeeded];
    if (self.text.layoutManager.allowsNonContiguousLayout) {
        NSRect viewport = self.window.contentView.bounds;
        viewport.size.height += 440;
        [self.text.layoutManager ensureLayoutForBoundingRect:viewport inTextContainer:self.text.textContainer];
    } else {
        [self.text.layoutManager ensureLayoutForTextContainer:self.text.textContainer];
        [self.text sizeToFit];
    }
    if ([self.text.string hasPrefix:@"JustMD Probe"] &&
        self.text.frame.size.height > self.window.contentView.bounds.size.height) mark("layout");
    [self.window makeKeyAndOrderFront:nil];
    [self.window makeFirstResponder:self.text];
    [self.window displayIfNeeded];
    mark("ordered");
    dispatch_async(dispatch_get_main_queue(), ^{
        if (getenv("JUSTMD_SCROLL_CHECK") && self.text.string.length) {
            NSRange end = NSMakeRange(self.text.string.length - 1, 1);
            [self.text scrollRangeToVisible:end];
            NSRect last = [self.text.layoutManager boundingRectForGlyphRange:
                [self.text.layoutManager glyphRangeForCharacterRange:end actualCharacterRange:NULL]
                inTextContainer:self.text.textContainer];
            last.origin.y += self.text.textContainerOrigin.y;
            if (NSIntersectsRect(self.text.visibleRect, last)) mark("end");
            [self.text scrollRangeToVisible:NSMakeRange(0,1)];
            if (self.text.visibleRect.origin.y < self.text.textContainerOrigin.y + 1) mark("top");
        }
        mark(self.window.occlusionState & NSWindowOcclusionStateVisible ? "visible" : "hidden");
    });
}

- (void)choose:(id)sender {
    NSOpenPanel *panel = [NSOpenPanel openPanel];
    if ([panel runModal] == NSModalResponseOK) [self openURL:panel.URL];
    else if (!self.window) [NSApp terminate:nil];
}

- (void)application:(NSApplication *)app openURLs:(NSArray<NSURL *> *)urls {
    if (urls.count) [self openURL:urls.firstObject];
}

- (void)applicationDidFinishLaunching:(NSNotification *)note {
    mark("setup");
    if (self.window) return;
    NSArray *args = NSProcessInfo.processInfo.arguments;
    if (args.count > 1) [self openURL:[NSURL fileURLWithPath:args[1]]];
    else [self choose:nil];
}

- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)app { return YES; }
@end

int main(void) {
    @autoreleasepool {
        mark("main");
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        Reader *delegate = [Reader new];
        NSApp.delegate = delegate;
        NSMenu *menu = [NSMenu new];
        NSMenuItem *item = [menu addItemWithTitle:@"" action:nil keyEquivalent:@""];
        item.submenu = [NSMenu new];
        [item.submenu addItemWithTitle:@"打开…" action:@selector(choose:) keyEquivalent:@"o"].target = delegate;
        [item.submenu addItemWithTitle:@"拷贝" action:@selector(copy:) keyEquivalent:@"c"];
        [item.submenu addItemWithTitle:@"全选" action:@selector(selectAll:) keyEquivalent:@"a"];
        [item.submenu addItemWithTitle:@"关闭窗口" action:@selector(performClose:) keyEquivalent:@"w"];
        [item.submenu addItemWithTitle:@"退出阅读器" action:@selector(terminate:) keyEquivalent:@"q"];
        NSApp.mainMenu = menu;
        [NSApp run];
    }
}
