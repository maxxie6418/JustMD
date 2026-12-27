#import "Reader.h"
#import "Core.h"
#import "Markup.h"

@interface JMDHeading : NSObject
@property(nonatomic, copy) NSString *title;
@property(nonatomic) NSUInteger level, display, source;
@end
@implementation JMDHeading
@end

@interface JMDDocument : NSObject
@property(nonatomic, strong) NSMutableArray<JMDHeading *> *headings;
@property(nonatomic, strong) JMDStyle *style;
@property(nonatomic, strong) NSMutableDictionary *styles;
@property(nonatomic, strong) NSMutableAttributedString *body;
@property(nonatomic, strong) JMDMarkup *markup;
@property(nonatomic, strong) NSString *error;
@end

@implementation JMDDocument
@end

static NSString *const JMDPreferencesChanged = @"JMDPreferencesChanged";

static NSDictionary *attributes(JMDDocument *doc, uint32_t flags) {
    if (!doc.styles[@(flags)]) doc.styles[@(flags)] = [doc.style attributes:flags];
    return doc.styles[@(flags)];
}

static void apply(void *ctx, size_t start, size_t length, uint32_t flags) {
    JMDDocument *doc = (__bridge JMDDocument *)ctx;
    [doc.body setAttributes:attributes(doc, flags) range:NSMakeRange(start, length)];
}

static NSString *string(const uint8_t *bytes, size_t len) {
    return [[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding];
}

static void append(void *ctx, const uint8_t *bytes, size_t len, uint32_t flags) {
    JMDDocument *doc = (__bridge JMDDocument *)ctx;
    [doc.body appendAttributedString:[[NSAttributedString alloc] initWithString:string(bytes, len)
        attributes:attributes(doc, flags)]];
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
    JMDCanvas *_canvas;
    NSView *_paper;
    NSArray<JMDWidthGrip *> *_grips;
    NSTextField *_widthHint;
    BOOL _treeVisible, _revealed, _updatingRail;
    CGFloat _pageLeft, _pageWidth, _treeLimit, _dragWidth, _dragCenter;
    NSUInteger _characters, _minutes, _dragAnchor;
    NSString *_format;
}

- (instancetype)init {
    return [self initWithDefaults:NSUserDefaults.standardUserDefaults];
}

- (instancetype)initWithDefaults:(NSUserDefaults *)defaults {
    if ((self = [super init])) {
        _state = jmd_create();
        _defaults = defaults;
        _loads = [NSOperationQueue new];
        _loads.maxConcurrentOperationCount = 1;
        _loads.qualityOfService = NSQualityOfServiceUserInitiated;
    }
    return self;
}

- (void)dealloc { jmd_destroy(_state); }

- (void)openURL:(NSURL *)url {
    if (!_window) _style = [[JMDStyle alloc] initWithDefaults:_defaults];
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
    JMDStyle *style = _style;
    [_loads addOperationWithBlock:^{
        @autoreleasepool {
            JMDDocument *doc = [JMDDocument new];
            doc.style = style;
            doc.body = [NSMutableAttributedString new];
            doc.headings = [NSMutableArray array];
            doc.styles = [NSMutableDictionary dictionary];
            [doc.body beginEditing];
            JMDLoad *loaded = jmd_load(url.fileSystemRepresentation, (__bridge void *)doc,
                                       append, heading, fail);
            [doc.body endEditing];
            if (loaded) doc.markup = [[JMDMarkup alloc] initWithLoad:loaded];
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
    _window = [[JMDWindow alloc] initWithContentRect:NSMakeRect(0, 0, 1160, 760)
        styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable |
            NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskFullSizeContentView
        backing:NSBackingStoreBuffered defer:NO];
    _window.releasedWhenClosed = NO;
    _window.restorable = NO;
    _window.minSize = NSMakeSize(400, 340);
    _window.titlebarAppearsTransparent = YES;
    _window.titleVisibility = NSWindowTitleHidden;
    _window.titlebarSeparatorStyle = NSTitlebarSeparatorStyleNone;
    _window.acceptsMouseMovedEvents = YES;
    NSWindow *front = NSApp.mainWindow;
    if ([front.delegate isKindOfClass:JMDReader.class]) {
        [_window setFrame:front.frame display:NO];
        [_window cascadeTopLeftFromPoint:NSMakePoint(NSMinX(front.frame)+22, NSMaxY(front.frame)-22)];
    } else if (![_window setFrameUsingName:@"NativeReader"]) {
        [_window center];
    }
    _canvas = [[JMDCanvas alloc] initWithFrame:_window.contentView.bounds];
    _window.contentView = _canvas;
    _window.delegate = self;
    _paper = [NSView new];
    _paper.wantsLayer = YES;
    _paper.layer.borderWidth = 1;
    _paper.layer.shadowOpacity = .09;
    _paper.layer.shadowRadius = 5;
    _paper.layer.shadowOffset = CGSizeMake(0,-2);
    [_canvas addSubview:_paper];
    _scroll = [JMDTextView scrollableTextView];
    // In the system's "always show scroll bars" mode a late scroller would
    // otherwise change line wrapping the next time the sidebar is toggled.
    _scroll.hasVerticalScroller = YES;
    _scroll.autohidesScrollers = NO;
    _scroll.automaticallyAdjustsContentInsets = NO;
    _scroll.contentInsets = NSEdgeInsetsZero;
    _scroll.drawsBackground = NO;
    _text = _scroll.documentView;
    _text.delegate = self;
    _text.drawsBackground = NO;
    _text.editable = NO;
    _text.selectable = YES;
    _text.usesFindBar = YES;
    _text.automaticLinkDetectionEnabled = NO;
    _text.textContainer.lineFragmentPadding = 0;
    _text.layoutManager.allowsNonContiguousLayout = YES;
    [_canvas addSubview:_scroll];

    __weak JMDReader *weak = self;
    _header = [JMDHeader new];
    _header.onCommand = ^(NSButton *button) { [weak performCommand:button]; };
    _outline = [JMDOutlineRail new];
    _outline.nextKeyView = _text;
    _outline.onJump = ^(NSInteger index) { [weak jumpToHeading:index]; };
    _outline.onModeChange = ^(NSInteger mode) { [weak setPreference:@"outline" value:mode]; };
    _workspace = [JMDWorkspace new];
    _workspace.onReady = ^{ [weak showTree:YES]; };
    _workspace.onClose = ^{ [weak showTree:NO]; };
    _workspace.onResize = ^(CGFloat width) { [weak resizeTree:width]; };
    _workspace.onOpen = ^(NSURL *file) { [weak openRelated:file]; };
    _workspace.onError = ^(NSString *message) { [weak showError:message]; };
    _status = [JMDStatus new];
    _grips = @[[JMDWidthGrip new], [JMDWidthGrip new]];
    for (JMDWidthGrip *grip in _grips) {
        grip.wantsLayer = YES;
        grip.onDrag = ^(CGFloat x, BOOL reset, BOOL finished) {
            [weak resizePage:x reset:reset finished:finished];
        };
        [_canvas addSubview:grip];
    }
    _widthHint = [NSTextField labelWithString:@""];
    _widthHint.alignment = NSTextAlignmentCenter;
    _widthHint.wantsLayer = YES;
    _widthHint.layer.cornerRadius = 12;
    _widthHint.hidden = YES;
    for (NSView *view in @[_outline, _workspace, _status, _widthHint, _header, _header.exitPill])
        [_canvas addSubview:view];
    _canvas.onHover = ^(BOOL hover) { [weak revealHeader:hover]; };
    _canvas.onAppearanceChange = ^{
        dispatch_async(dispatch_get_main_queue(), ^{ [weak systemAppearanceChanged]; });
    };
    _window.onEscape = ^BOOL { return [weak escape]; };
    _window.onFiles = ^(NSArray *files) {
        [NSApp.delegate application:NSApp openURLs:files];
    };
    [_window registerForDraggedTypes:@[NSPasteboardTypeFileURL]];
    [_text unregisterDraggedTypes];
    NSNotificationCenter *events = NSNotificationCenter.defaultCenter;
    [events addObserver:self selector:@selector(scrolled:) name:NSViewBoundsDidChangeNotification object:_scroll.contentView];
    [events addObserver:self selector:@selector(updateInset:) name:NSViewFrameDidChangeNotification object:_scroll.contentView];
    _scroll.contentView.postsFrameChangedNotifications = YES;
    _scroll.contentView.postsBoundsChangedNotifications = YES;
    [events addObserver:self selector:@selector(settingsChanged:) name:JMDPreferencesChanged object:_defaults];
    [self applyColors];
    [self layout];
}

- (void)display:(JMDDocument *)doc url:(NSURL *)url {
    if (!_window) [self createWindow];
    _active = doc;
    _showingSource = NO;
    _text.markup = nil;
    if (doc.style != _style) [self restyle];
    else [doc.markup styleBody:doc.body style:_style width:_pageWidth];
    __weak JMDReader *weak = self;
    __weak JMDDocument *owner = doc;
    doc.markup.imageReady = ^(NSRange range) { [weak pictureLoaded:range document:owner]; };
    _window.title = url.lastPathComponent;
    _window.representedURL = url;
    _header.filename.stringValue = url.lastPathComponent;
    _header.filename.toolTip = url.path;
    _workspace.currentURL = url;
    if (_treeVisible && NSWidth(_canvas.bounds) < 768) [self showTree:NO];
    [_outline setTitles:[doc.headings valueForKey:@"title"] levels:[doc.headings valueForKey:@"level"]];
    [_text.textStorage setAttributedString:doc.body];
    _text.markup = doc.markup;
    NSMutableString *format = [NSMutableString new];
    jmd_status(_state, &_characters, &_minutes, (__bridge void *)format, copyText);
    _format = format.copy;
    [self updateControls];
    [_window makeFirstResponder:_text];
    [_window makeKeyAndOrderFront:nil];
    NSUInteger pos = jmd_resume(_state);
    _text.selectedRange = NSMakeRange(pos, 0);
    [self scrollTo:pos];
    [self scrolled:nil];
    NSMutableArray *recent = [[_defaults stringArrayForKey:@"recent"] mutableCopy] ?: [NSMutableArray array];
    [recent removeObject:url.path];
    [recent insertObject:url.path atIndex:0];
    [_defaults setObject:[recent subarrayWithRange:NSMakeRange(0, MIN(5, recent.count))] forKey:@"recent"];
}

- (void)applyColors {
    _window.appearance = !_style.theme ? nil : [NSAppearance appearanceNamed:
        _style.dark ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
    _window.backgroundColor = [_defaults boolForKey:@"paper"] ? _style.desk : _style.background;
    _paper.layer.backgroundColor = _style.background.CGColor;
    _paper.layer.borderColor = _style.separator.CGColor;
    _widthHint.layer.backgroundColor = _style.foreground.CGColor;
    _widthHint.textColor = _style.background;
    [_outline setForeground:_style.foreground secondary:_style.secondary accent:_style.accent background:_style.background];
    [_workspace setForeground:_style.foreground secondary:_style.secondary accent:_style.accent background:_style.chrome];
    _text.selectedTextAttributes = @{NSBackgroundColorAttributeName:[_style.accent colorWithAlphaComponent:.28]};
    _text.linkTextAttributes = @{NSForegroundColorAttributeName:_style.accent,
                                 NSUnderlineStyleAttributeName:@(NSUnderlineStyleSingle),
                                 NSCursorAttributeName:NSCursor.pointingHandCursor};
    _scroll.scrollerKnobStyle = _style.dark ? NSScrollerKnobStyleLight : NSScrollerKnobStyleDark;
}

- (void)restyle {
    _active.style = _style;
    _active.styles = [NSMutableDictionary dictionary];
    [_active.body beginEditing];
    jmd_restyle(_state, (__bridge void *)_active, apply);
    [_active.body endEditing];
    _active.styles = nil;
    [_active.markup styleBody:_active.body style:_style width:_pageWidth];
}

- (void)systemAppearanceChanged {
    if (!_window || _style.theme) return;
    JMDStyle *system = [[JMDStyle alloc] initWithDefaults:_defaults];
    if (system.dark != _style.dark) [self settingsChanged:nil];
}

- (void)setPreference:(NSString *)key value:(NSInteger)value {
    if ([key isEqual:@"width"]) [_defaults removeObjectForKey:@"customWidth"];
    [_defaults setInteger:value forKey:key];
    [NSNotificationCenter.defaultCenter postNotificationName:JMDPreferencesChanged object:_defaults userInfo:@{@"key":key}];
}

- (void)settingsChanged:(NSNotification *)note {
    NSString *key = note.userInfo[@"key"];
    BOOL style = !key || [@[@"palette", @"fontSize", @"family", @"lineHeight", @"paragraph"] containsObject:key];
    BOOL reflow = style || [key isEqual:@"width"] || [key isEqual:@"customWidth"];
    NSUInteger top = reflow ? self.topOffset : 0;
    NSRange selection = _text.selectedRange;
    if (style) {
        _style = [[JMDStyle alloc] initWithDefaults:_defaults];
        if (_active) {
            [self restyle];
            if (_showingSource) [_text.textStorage setAttributes:_style.sourceAttributes range:NSMakeRange(0,_text.string.length)];
            else [_text.textStorage setAttributedString:_active.body];
            _text.selectedRange = selection;
        }
    }
    if (style || [key isEqual:@"paper"]) [self applyColors];
    [self layout];
    if (reflow) [self scrollTo:top];
}

- (void)updateControls {
    [_header updateStyle:_style source:_showingSource focused:_focused tree:!_workspace.hidden];
    [_status setCount:_characters style:_style];
    _status.detail = [NSString stringWithFormat:@"约 %lu 分钟\n%@\n正文宽度  %ld px\n%@",_minutes,
        _showingSource ? @"源码 · 只读" : @"预览模式", (long)_pageWidth, _format ?: @""];
}

- (void)updateInset:(NSNotification *)note {
    if (!_pageWidth) return;
    CGFloat inset = MAX(12, (NSWidth(_scroll.contentView.bounds)-_pageWidth)/2);
    if (!NSEqualSizes(_text.textContainerInset, NSMakeSize(inset,42)))
        _text.textContainerInset = NSMakeSize(inset,42);
}

- (void)layout {
    if (!_canvas) return;
    CGFloat width = NSWidth(_canvas.bounds), height = NSHeight(_canvas.bounds);
    CGFloat top = 38, available = height - (_focused ? 0 : top);
    _header.frame = NSMakeRect(0,height-top,width,top);
    _header.hidden = _focused && !_revealed;
    _header.exitPill.hidden = !_focused;
    [_header.exitPill setFrameOrigin:NSMakePoint(width-68,available-40-(_revealed ? top : 0))];
    _header.exitPill.alphaValue = .74;
    for (int i = NSWindowCloseButton; i <= NSWindowZoomButton; ++i) {
        [_window standardWindowButton:i].hidden = _header.hidden;
    }
    // The left gutter is reserved even with the tree closed. Narrow windows
    // overlay the tree. Neither the tree nor the rail can reflow the page.
    BOOL narrow = width < 768;
    CGFloat left = narrow ? 46 : 196, right = narrow ? 46 : 64;
    CGFloat maxWidth = MIN(2200, width-left-right);
    CGFloat preferred = [_defaults integerForKey:@"customWidth"] ?: [_defaults integerForKey:@"width"] ?: 760;
    CGFloat previous = _pageWidth;
    _pageWidth = MIN(maxWidth, MAX(460, _dragWidth ?: preferred));
    _pageLeft = floor(MAX(left,(width-_pageWidth)/2));
    CGFloat scrollLeft = MAX(0, 2*_pageLeft+_pageWidth-width);
    // In a narrow window the counter cannot sit in a side gutter. Keep the
    // last visible line above it, including half-way through a long document.
    _status.hidden = _focused ? ![_defaults boolForKey:@"focusStatus"] : [_defaults boolForKey:@"hideStatus"];
    CGFloat bottom = narrow && !_status.hidden ? 44 : 0;
    NSRect frame = NSMakeRect(scrollLeft,bottom,width-scrollLeft,available-bottom);
    if (!NSEqualRects(frame,_scroll.frame)) {
        _scroll.frame = frame;
        [_scroll tile];
    }
    [self updateInset:nil];
    if (_active && previous != _pageWidth) {
        [_active.markup resizeImages:_active.body width:_pageWidth
            view:_text.markup == _active.markup ? _text.textStorage : nil];
    }
    _paper.hidden = ![_defaults boolForKey:@"paper"];
    _paper.frame = NSMakeRect(_pageLeft-20,-2,_pageWidth+40,available+3);
    _treeLimit = narrow ? MIN(460,width-44) : MIN(460,_pageLeft-16);
    CGFloat treeWidth = MIN(_treeLimit, MAX(180, [_defaults integerForKey:@"treeWidth"] ?: 240));
    _workspace.hidden = !_treeVisible || _focused;
    _workspace.frame = NSMakeRect(0,0,treeWidth,available);
    if (narrow && !_workspace.hidden) _status.hidden = YES;
    [_status setFrameOrigin:NSMakePoint(14+(_workspace.hidden ? 0 : treeWidth),14)];
    _outline.frame = NSMakeRect(width-262,16,240,available-32);
    NSInteger mode = [_defaults integerForKey:@"outline"];
    if (_focused) mode = [_defaults boolForKey:@"focusOutline"] ? (mode == 2 ? 0 : mode) : 2;
    if (_outline.mode != mode) {
        _outline.mode = mode;
        [self scrolled:nil];
    }
    _grips[0].frame = NSMakeRect(_pageLeft-12,0,8,available);
    _grips[1].frame = NSMakeRect(_pageLeft+_pageWidth+3,0,8,available);
    _widthHint.frame = NSMakeRect(floor(_pageLeft+_pageWidth/2)-45,available-32,90,24);
    [self updateControls];
}
- (void)windowDidResize:(NSNotification *)note { [self layout]; }
- (void)resizePage:(CGFloat)x reset:(BOOL)reset finished:(BOOL)finished {
    if (reset) {
        _dragWidth = 0;
        [_defaults removeObjectForKey:@"customWidth"];
        [self setPreference:@"width" value:[_defaults integerForKey:@"width"] ?: 760];
        return;
    }
    if (finished && !_dragWidth) return;
    if (!_dragWidth) {
        _dragCenter = _pageLeft+_pageWidth/2;
        _dragAnchor = self.topOffset;
    }
    _dragWidth = MAX(460,round(2*fabs(_dragCenter-x)));
    [self layout];
    [self scrollTo:_dragAnchor];
    _widthHint.hidden = finished;
    _widthHint.stringValue = [NSString stringWithFormat:@"%ld px",(long)_pageWidth];
    for (JMDWidthGrip *grip in _grips)
        grip.layer.backgroundColor = finished ? NULL : [_style.accent colorWithAlphaComponent:.2].CGColor;
    if (finished) {
        _dragWidth = 0;
        [self setPreference:@"customWidth" value:_pageWidth];
    }
}
- (void)resizeTree:(CGFloat)width {
    [_defaults setInteger:MIN(_treeLimit, MAX(180, width)) forKey:@"treeWidth"];
    [self layout];
}
- (void)showTree:(BOOL)visible {
    if (visible && _focused) [self toggleFocus:nil];
    _treeVisible = visible;
    [self layout];
    if (!visible) [_window makeFirstResponder:_text];
}
- (void)chooseFolder:(id)sender { [_workspace chooseFolder:_window]; }
- (void)toggleTree:(id)sender {
    if (!_workspace.rootURL) [self chooseFolder:nil];
    else [self showTree:!_treeVisible];
}
- (void)openRelated:(NSURL *)url {
    if ([NSApp.delegate isKindOfClass:JMDApplication.class]) [(JMDApplication *)NSApp.delegate open:url replacing:self];
    else [self openURL:url];
}
- (BOOL)escape {
    if (_scroll.findBarVisible) { _scroll.findBarVisible = NO; [_window makeFirstResponder:_text]; }
    else if (_focused) [self toggleFocus:nil];
    else if (_treeVisible && NSWidth(_canvas.bounds) < 768) [self showTree:NO];
    else return NO;
    return YES;
}
- (void)toggleFocus:(id)sender {
    _focused = !_focused;
    _revealed = NO;
    _canvas.focused = _focused;
    [_canvas updateTrackingAreas];
    [self layout];
    [_window makeFirstResponder:_text];
}
- (void)revealHeader:(BOOL)hover {
    if (!_focused || _revealed == hover) return;
    _revealed = hover;
    [self layout];
    if (hover && !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion) {
        _header.alphaValue = .4;
        [NSAnimationContext runAnimationGroup:^(NSAnimationContext *context) {
            context.duration = .12;
            _header.animator.alphaValue = 1;
        } completionHandler:nil];
    }
}
- (void)scrolled:(NSNotification *)note {
    if (!_active || _updatingRail || !_text.string.length) return;
    _updatingRail = YES;
    NSUInteger pos = self.topOffset;
    if (!_showingSource && _text.markup) [_active.markup loadImagesNear:pos];
    NSInteger low = 0, high = _active.headings.count;
    while (low < high) {
        NSInteger mid = (low+high)/2;
        JMDHeading *item = _active.headings[mid];
        if ((_showingSource ? item.source : item.display) <= pos) low = mid+1;
        else high = mid;
    }
    _outline.currentIndex = low-1;
    _updatingRail = NO;
}
- (void)windowWillClose:(NSNotification *)note {
    [NSNotificationCenter.defaultCenter removeObserver:self];
    if (!_window.zoomed && !(_window.styleMask & NSWindowStyleMaskFullScreen)) [_window saveFrameUsingName:@"NativeReader"];
    [_loads cancelAllOperations];
    jmd_close(_state);
    _pendingURL = nil;
    _active = nil;
    _text = nil;
    _scroll = nil;
    _outline = nil;
    _workspace = nil;
    _canvas = nil;
    _paper = nil;
    _grips = nil;
    _widthHint = nil;
    _header = nil;
    _status = nil;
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

- (void)pictureLoaded:(NSRange)range document:(JMDDocument *)owner {
    if (!owner || owner != _active) return;
    [owner.markup refreshPicture:range body:owner.body width:_pageWidth];
    if (_showingSource) return;
    NSUInteger top = self.topOffset;
    NSRange selection = _text.selectedRange;
    [_text.textStorage replaceCharactersInRange:range withAttributedString:
        [owner.body attributedSubstringFromRange:range]];
    _text.selectedRange = selection;
    if (top > range.location) [self scrollTo:top];
    [owner.markup loadImagesNear:top];
}

typedef struct {
    uint8_t kind;
    size_t heading;
    NSString *value;
} JMDResolved;

static void resolved(void *context, uint8_t kind, size_t index, JMDBytes value) {
    JMDResolved *result = context;
    result->kind = kind;
    result->heading = index;
    result->value = string(value.data,value.length);
}

- (BOOL)textView:(NSTextView *)view clickedOnLink:(id)link atIndex:(NSUInteger)charIndex {
    if (_showingSource || view != _text || ![link isKindOfClass:NSNumber.class]) return YES;
    JMDResolved result = {0};
    jmd_resolve_link(_state, [link unsignedIntegerValue], &result, resolved);
    switch (result.kind) {
        case 1: [self jumpToHeading:result.heading]; break;
        case 2: [self openRelated:[NSURL fileURLWithPath:result.value]]; break;
        case 3: {
            NSURL *url = [NSURL URLWithString:result.value];
            if (!url || ![NSWorkspace.sharedWorkspace openURL:url]) [self showError:@"无法打开网页。"];
            break;
        }
        default: [self showError:result.value ?: @"无法打开链接。"];
    }
    return YES;
}

- (void)textView:(NSTextView *)view clickedOnCell:(id<NSTextAttachmentCell>)cell
          inRect:(NSRect)rect atIndex:(NSUInteger)index {
    if (view == _text) [_text.markup showImageAt:index inView:view];
}

- (void)copyCode:(id)sender {
    if (![_text copyCodeAt:_text.selectedRange.location to:NSPasteboard.generalPasteboard]) NSBeep();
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
    NSRange selection = _text.selectedRange;
    NSUInteger top = self.topOffset;
    NSUInteger anchor = top ? jmd_map(_state, top, source, false) : 0;
    NSUInteger start = jmd_map(_state, selection.location, source, false);
    NSUInteger end = selection.length ? jmd_map(_state, NSMaxRange(selection), source, true) : start;
    NSAttributedString *body = _active.body;
    if (source) {
        body = [[NSAttributedString alloc] initWithString:self.sourceText attributes:_style.sourceAttributes];
    }
    _showingSource = source;
    _text.markup = nil;
    [self updateControls];
    [_text.textStorage setAttributedString:body];
    if (!source) _text.markup = _active.markup;
    start = MIN(start, body.length);
    _text.selectedRange = NSMakeRange(start, MAX(start, MIN(end, body.length)) - start);
    [self scrollTo:anchor];
    if (selection.length) [_text scrollRangeToVisible:_text.selectedRange];
    [self scrolled:nil];
    [_window makeFirstResponder:_text];
}

- (void)toggleOutline:(id)sender {
    if (_focused) [self setPreference:@"focusOutline" value:![_defaults boolForKey:@"focusOutline"]];
    else [self setPreference:@"outline" value:_outline.mode == 1 ? 0 : 1];
}
- (void)jumpToHeading:(NSInteger)index {
    if (index < 0 || index >= (NSInteger)_active.headings.count) return;
    JMDHeading *item = _active.headings[index];
    NSUInteger offset = _showingSource ? item.source : item.display;
    _text.selectedRange = NSMakeRange(offset, 0);
    [self scrollTo:offset];
    _outline.currentIndex = index;
    [_window makeFirstResponder:_text];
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
