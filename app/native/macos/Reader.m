#import "Reader.h"
#import "Core.h"

@interface JMDHeading : NSObject
@property(nonatomic, copy) NSString *title;
@property(nonatomic) NSUInteger level, display, source;
@end
@implementation JMDHeading
@end

@interface JMDDocument : NSObject
@property(nonatomic, strong) NSMutableArray<JMDHeading *> *headings;
@property(nonatomic, strong) NSMutableDictionary *styles;
@property(nonatomic, strong) NSMutableAttributedString *body;
@property(nonatomic, strong) NSString *error;
@end

@implementation JMDDocument
@end

static NSDictionary *attributes(NSMutableDictionary *styles, uint32_t flags) {
    if (styles[@(flags)]) return styles[@(flags)];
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
    return styles[@(flags)] = @{NSFontAttributeName: font, NSParagraphStyleAttributeName: p,
        NSForegroundColorAttributeName: color, NSObliquenessAttributeName: @(flags & 16 ? .2 : 0)};
}

static NSString *string(const uint8_t *bytes, size_t len) {
    return [[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding];
}

static void append(void *ctx, const uint8_t *bytes, size_t len, uint32_t flags) {
    JMDDocument *doc = (__bridge JMDDocument *)ctx;
    [doc.body appendAttributedString:[[NSAttributedString alloc] initWithString:string(bytes, len)
        attributes:attributes(doc.styles, flags)]];
}

static void fail(void *ctx, const uint8_t *bytes, size_t len) {
    ((__bridge JMDDocument *)ctx).error = string(bytes, len);
}

static void copyText(void *ctx, const uint8_t *bytes, size_t len) {
    [(__bridge NSMutableString *)ctx appendString:string(bytes, len)];
}

static void heading(void *ctx, const uint8_t *bytes, size_t len, uint8_t level,
                    size_t display, size_t source) {
    JMDHeading *item = [JMDHeading new];
    item.title = string(bytes, len);
    item.level = level;
    item.display = display;
    item.source = source;
    [((__bridge JMDDocument *)ctx).headings addObject:item];
}

@implementation JMDReader {
    JMDState *_state;
    JMDDocument *_active;
    NSScrollView *_scroll;
    NSScrollView *_sidebar;
    NSSegmentedControl *_mode;
    BOOL _outlineVisible;
}

- (instancetype)init {
    if ((self = [super init])) {
        _state = jmd_create();
        _loads = [NSOperationQueue new];
        _loads.maxConcurrentOperationCount = 1;
        _loads.qualityOfService = NSQualityOfServiceUserInitiated;
    }
    return self;
}

- (void)dealloc { jmd_destroy(_state); }

- (void)openURL:(NSURL *)url {
    uint64_t ticket = jmd_begin(_state);
    [_loads cancelAllOperations];
    _pendingURL = url;
    if (!url.isFileURL || !url.fileSystemRepresentation) {
        jmd_fail(_state, ticket);
        _pendingURL = nil;
        [self showError:@"请选择本地 Markdown 文件。"];
        return;
    }
    __weak JMDReader *weakSelf = self;
    [_loads addOperationWithBlock:^{
        @autoreleasepool {
            JMDDocument *doc = [JMDDocument new];
            doc.body = [NSMutableAttributedString new];
            doc.headings = [NSMutableArray array];
            doc.styles = [NSMutableDictionary dictionary];
            [doc.body beginEditing];
            JMDLoad *loaded = jmd_load(url.fileSystemRepresentation, (__bridge void *)doc,
                                       append, heading, fail);
            [doc.body endEditing];
            doc.styles = nil;
            dispatch_async(dispatch_get_main_queue(), ^{
                JMDReader *reader = weakSelf;
                if (!loaded) {
                    if (reader && jmd_fail(reader->_state, ticket)) {
                        reader->_pendingURL = nil;
                        [reader showError:doc.error];
                    }
                    return;
                }
                // Consume even a stale result. A failed switch leaves the old view intact.
                if (!jmd_accept(reader ? reader->_state : NULL, ticket, loaded, reader.displayAnchor)) return;
                reader->_pendingURL = nil;
                [reader display:doc url:url];
            });
        }
    }];
}

- (void)createWindow {
    _window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 960, 700)
        styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
            NSWindowStyleMaskResizable | NSWindowStyleMaskMiniaturizable
        backing:NSBackingStoreBuffered defer:NO];
    _window.releasedWhenClosed = NO;
    _window.restorable = NO;
    _window.minSize = NSMakeSize(400, 340);
    _window.delegate = self;
    NSWindow *front = NSApp.mainWindow;
    if ([front.delegate isKindOfClass:JMDReader.class]) {
        [_window cascadeTopLeftFromPoint:NSMakePoint(NSMinX(front.frame) + 22, NSMaxY(front.frame) - 22)];
    } else {
        [_window center];
    }
    _scroll = [NSTextView scrollableTextView];
    _text = _scroll.documentView;
    _text.editable = NO;
    _text.selectable = YES;
    _text.usesFindBar = YES;
    _text.automaticLinkDetectionEnabled = NO;
    _text.textContainer.lineFragmentPadding = 0;
    [_window.contentView addSubview:_scroll];

    _sidebar = [NSScrollView new];
    _sidebar.hasVerticalScroller = YES;
    _sidebar.autohidesScrollers = YES;
    _outline = [NSTableView new];
    _outline.headerView = nil;
    _outline.style = NSTableViewStyleSourceList;
    _outline.rowHeight = 30;
    _outline.allowsEmptySelection = YES;
    _outline.columnAutoresizingStyle = NSTableViewUniformColumnAutoresizingStyle;
    [_outline addTableColumn:[[NSTableColumn alloc] initWithIdentifier:@"heading"]];
    _outline.delegate = self;
    _outline.dataSource = self;
    _outline.target = self;
    _outline.action = @selector(outlineClick:);
    [_outline setAccessibilityLabel:@"文档大纲"];
    _sidebar.documentView = _outline;
    [_window.contentView addSubview:_sidebar];
    _window.toolbarStyle = NSWindowToolbarStyleUnifiedCompact;
    NSToolbar *toolbar = [[NSToolbar alloc] initWithIdentifier:@"Reader"];
    toolbar.displayMode = NSToolbarDisplayModeIconOnly;
    toolbar.delegate = self;
    _window.toolbar = toolbar;
    [self layout];
}

- (void)display:(JMDDocument *)doc url:(NSURL *)url {
    if (!_window) [self createWindow];
    _active = doc;
    _showingSource = NO;
    _mode.selectedSegment = 0;
    [_outline deselectAll:nil];
    [_outline reloadData];
    [_outline scrollPoint:NSZeroPoint];
    [_text.textStorage setAttributedString:doc.body];
    _window.title = url.lastPathComponent;
    _window.representedURL = url;
    [_window makeFirstResponder:_text];
    [_window makeKeyAndOrderFront:nil];
    NSUInteger pos = jmd_resume(_state);
    _text.selectedRange = NSMakeRange(pos, 0);
    [self scrollTo:pos];
}

- (void)layout {
    NSRect frame = _window.contentView.bounds;
    CGFloat width = _outlineVisible ? MIN(240, floor(frame.size.width * .33)) : 0;
    _sidebar.hidden = !_outlineVisible;
    _sidebar.frame = NSMakeRect(0, 0, width, frame.size.height);
    if (width) [_outline sizeLastColumnToFit];
    _scroll.frame = NSMakeRect(width, 0, frame.size.width-width, frame.size.height);
    _text.textContainerInset = NSMakeSize(MAX(20, (frame.size.width - width - 740) / 2), 30);
}
- (void)windowDidResize:(NSNotification *)note { [self layout]; }
- (void)windowWillClose:(NSNotification *)note {
    [_loads cancelAllOperations];
    jmd_close(_state);
    _pendingURL = nil;
    _active = nil;
    _text = nil;
    _scroll = nil;
    _outline = nil;
    _sidebar = nil;
    _mode = nil;
    _window = nil;
    if (self.didClose) self.didClose(self);
}

- (NSUInteger)topOffset {
    if (!_text.string.length || NSMinY(_text.visibleRect) < 1) return 0;
    NSPoint point = NSMakePoint(_text.textContainerOrigin.x + 1, NSMinY(_text.visibleRect) + 3);
    return MIN([_text characterIndexForInsertionAtPoint:point], _text.string.length);
}
- (NSUInteger)displayAnchor {
    return _showingSource ? jmd_map(_state, self.topOffset, false, false) : self.topOffset;
}
- (void)scrollTo:(NSUInteger)offset {
    if (!offset || !_text.string.length) {
        [_text scrollToBeginningOfDocument:nil];
        return;
    }
    NSRange character = NSMakeRange(MIN(offset, _text.string.length - 1), 1);
    NSLayoutManager *layout = _text.layoutManager;
    NSRange glyphs = [layout glyphRangeForCharacterRange:character actualCharacterRange:NULL];
    NSRect rect = [layout boundingRectForGlyphRange:glyphs inTextContainer:_text.textContainer];
    // After swapping a short document for a long one, TextKit may only have
    // measured up to the target. Lay out one viewport so scrolling isn't clamped.
    NSRect viewport = NSMakeRect(0, NSMinY(rect), _text.bounds.size.width, _scroll.contentSize.height);
    [layout ensureLayoutForBoundingRect:viewport inTextContainer:_text.textContainer];
    [_text scrollPoint:NSMakePoint(0, MAX(0, NSMinY(rect) + _text.textContainerOrigin.y - 3))];
}

- (NSString *)sourceText {
    NSMutableString *source = [NSMutableString new];
    jmd_source(_state, (__bridge void *)source, copyText);
    return source;
}
- (void)copySource:(id)sender {
    if (!_active) return;
    [NSPasteboard.generalPasteboard clearContents];
    [NSPasteboard.generalPasteboard setString:self.sourceText forType:NSPasteboardTypeString];
}

- (void)toggleSource:(id)sender {
    if (!_active) return;
    BOOL source = !_showingSource;
    if (_mode && sender == _mode && source != _mode.selectedSegment) return;
    NSRange selection = _text.selectedRange;
    NSUInteger top = self.topOffset;
    NSUInteger anchor = top ? jmd_map(_state, top, source, false) : 0;
    NSUInteger start = jmd_map(_state, selection.location, source, false);
    NSUInteger end = selection.length ? jmd_map(_state, NSMaxRange(selection), source, true) : start;
    NSAttributedString *body = _active.body;
    if (source) {
        body = [[NSAttributedString alloc] initWithString:self.sourceText attributes:@{
            NSFontAttributeName: [NSFont monospacedSystemFontOfSize:14 weight:NSFontWeightRegular],
            NSForegroundColorAttributeName: NSColor.labelColor}];
    }
    _showingSource = source;
    _mode.selectedSegment = source;
    [_text.textStorage setAttributedString:body];
    start = MIN(start, body.length);
    _text.selectedRange = NSMakeRange(start, MAX(start, MIN(end, body.length)) - start);
    [self scrollTo:anchor];
    if (selection.length) [_text scrollRangeToVisible:_text.selectedRange];
    [_window makeFirstResponder:_text];
}

- (void)toggleOutline:(id)sender {
    NSUInteger anchor = self.topOffset;
    _outlineVisible = !_outlineVisible;
    [self layout];
    [self scrollTo:anchor];
}
- (NSInteger)numberOfRowsInTableView:(NSTableView *)view { return _active.headings.count; }
- (NSView *)tableView:(NSTableView *)view viewForTableColumn:(NSTableColumn *)column row:(NSInteger)row {
    JMDHeading *item = _active.headings[row];
    NSTextField *label = [NSTextField labelWithString:item.title];
    label.toolTip = item.title;
    label.lineBreakMode = NSLineBreakByTruncatingTail;
    label.font = [NSFont systemFontOfSize:13 weight:item.level == 1 ? NSFontWeightSemibold : NSFontWeightRegular];
    NSMutableParagraphStyle *style = [NSMutableParagraphStyle new];
    style.firstLineHeadIndent = (item.level - 1) * 10;
    style.lineBreakMode = NSLineBreakByTruncatingTail;
    label.attributedStringValue = [[NSAttributedString alloc] initWithString:item.title
        attributes:@{NSParagraphStyleAttributeName:style, NSFontAttributeName:label.font}];
    return label;
}
- (void)outlineClick:(id)sender { [self jumpToHeading:_outline.selectedRow]; }
- (void)jumpToHeading:(NSInteger)index {
    if (index < 0 || index >= (NSInteger)_active.headings.count) return;
    JMDHeading *item = _active.headings[index];
    NSUInteger offset = _showingSource ? item.source : item.display;
    _text.selectedRange = NSMakeRange(offset, 0);
    [self scrollTo:offset];
    [_window makeFirstResponder:_text];
}

- (NSArray *)toolbarDefaultItemIdentifiers:(NSToolbar *)bar {
    return @[@"outline", NSToolbarFlexibleSpaceItemIdentifier, @"mode", @"find"];
}
- (NSArray *)toolbarAllowedItemIdentifiers:(NSToolbar *)bar {
    return [self toolbarDefaultItemIdentifiers:bar];
}
- (NSToolbarItem *)toolbar:(NSToolbar *)toolbar itemForItemIdentifier:(NSString *)identifier
        willBeInsertedIntoToolbar:(BOOL)insert {
    NSToolbarItem *item = [[NSToolbarItem alloc] initWithItemIdentifier:identifier];
    if ([identifier isEqual:@"mode"]) {
        _mode = [NSSegmentedControl segmentedControlWithLabels:@[@"阅读", @"源码"]
            trackingMode:NSSegmentSwitchTrackingSelectOne target:self action:@selector(toggleSource:)];
        _mode.selectedSegment = _showingSource;
        item.label = @"显示模式";
        item.view = _mode;
    } else {
        BOOL outline = [identifier isEqual:@"outline"];
        item.label = outline ? @"大纲" : @"查找";
        item.toolTip = outline ? @"显示或隐藏大纲" : @"在文档中查找";
        item.image = [NSImage imageWithSystemSymbolName:outline ? @"sidebar.left" : @"magnifyingglass"
                              accessibilityDescription:item.label];
        item.target = self;
        item.action = outline ? @selector(toggleOutline:) : @selector(find:);
    }
    return item;
}
- (void)find:(id)sender {
    NSMenuItem *item = [NSMenuItem new];
    item.tag = NSTextFinderActionShowFindInterface;
    [_text performTextFinderAction:item];
}

- (void)showError:(NSString *)message {
    NSAlert *alert = [NSAlert new];
    alert.messageText = @"无法打开文档";
    alert.informativeText = message;
    if (_window) [alert beginSheetModalForWindow:_window completionHandler:nil];
    else {
        [alert runModal];
        if (self.didClose) self.didClose(self);
    }
}
@end
