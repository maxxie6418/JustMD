#import "Reader.h"
#import "Core.h"
#import "Editing.h"
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import "Markup.h"
#import "Welcome.h"
#import "AppearancePanel.h"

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
@property(nonatomic) BOOL prepared, collapsed, bom;
@property(nonatomic) NSMutableArray<NSDictionary *> *fields;
@property(nonatomic) uint64_t revision;
@property(nonatomic) JMDFileWatch *watch;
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
    // The Rust decoder has already removed a file BOM. A second U+FEFF
    // belongs to the user's text, even at the beginning of a callback.
    if (len >= 3 && bytes[0]==0xef && bytes[1]==0xbb && bytes[2]==0xbf) {
        NSUInteger start = 3;
        while (len-start >= 3 && bytes[start]==0xef && bytes[start+1]==0xbb && bytes[start+2]==0xbf) start+=3;
        NSString *prefix = [@"" stringByPaddingToLength:start/3 withString:@"\uFEFF" startingAtIndex:0];
        return [prefix stringByAppendingString:[[NSString alloc] initWithBytes:bytes+start length:len-start
            encoding:NSUTF8StringEncoding]];
    }
    return [[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding];
}

static void property(void *ctx, JMDBytes key, JMDBytes value, uint8_t kind) {
    JMDDocument *doc = (__bridge JMDDocument *)ctx;
    [doc.fields addObject:@{@"key":string(key.data,key.length), @"value":string(value.data,value.length), @"kind":@(kind)}];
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

// Source changes project from memory. Neither preview nor undo needs to
// reopen the path, which may no longer contain this tab's version.
static JMDLoad *prepare(JMDDocument *doc, NSURL *url, NSString *edited) {
    doc.body = [NSMutableAttributedString new];
    doc.headings = [NSMutableArray array];
    doc.styles = [NSMutableDictionary dictionary];
    [doc.body beginEditing];
    JMDLoad *loaded = NULL;
    if (edited) {
        NSData *text = [edited dataUsingEncoding:NSUTF8StringEncoding];
        if (text) {
            loaded = jmd_edited(url.fileSystemRepresentation,
                (JMDBytes){text.bytes,text.length},doc.bom,doc.revision,(__bridge void *)doc,append,heading,fail);
        } else doc.error = @"源码无法转换为 UTF-8。";
    } else {
        doc.watch = [[JMDFileWatch alloc] initWithURL:url];
        loaded = jmd_load(url.fileSystemRepresentation,(__bridge void *)doc,append,heading,fail);
    }
    [doc.body endEditing];
    if (loaded) {
        doc.markup = [[JMDMarkup alloc] initWithLoad:loaded];
        doc.fields = [NSMutableArray array];
        doc.revision = jmd_metadata(loaded,(__bridge void *)doc,property);
        doc.bom = jmd_bom(loaded);
    }
    doc.styles = nil;
    return loaded;
}

// A tab retains its own Rust session. Switching never reopens the file,
// so the visible version, selection and source mapping stay together.
@interface JMDTab : NSObject
@property(nonatomic, readonly) JMDState *state;
@property(nonatomic) JMDDocument *document;
@property(nonatomic) JMDSourceSession *editor;
@property(nonatomic) NSURL *url, *pending;
@property(nonatomic) NSURL *key, *pendingKey;
@property(nonatomic) uint64_t ticket;
@property(nonatomic) NSUInteger anchor;
@property(nonatomic) NSRange selection;
@property(nonatomic) BOOL source;
@end
@implementation JMDTab
- (instancetype)init {
    if ((self = [super init])) _state = jmd_create();
    return self;
}
- (void)dealloc { jmd_destroy(_state); }
@end

static NSURL *fileKey(NSURL *url) {
    return url.URLByStandardizingPath.URLByResolvingSymlinksInPath;
}

@implementation JMDReader {
    JMDTab *_tab;
    NSMutableArray<JMDTab *> *_tabs, *_pending;
    JMDWelcome *_welcome;
    JMDAppearancePanel *_panel;
    NSScrollView *_sample;
    JMDDropOverlay *_overlay;
    JMDDocument *_active;
    NSScrollView *_scroll;
    JMDCanvas *_canvas;
    NSView *_paper;
    NSArray<JMDWidthGrip *> *_grips;
    NSTextField *_widthHint;
    BOOL _treeVisible, _revealed, _updatingRail, _activatePending;
    CGFloat _pageLeft, _pageWidth, _treeLimit, _dragWidth, _dragCenter;
    NSUInteger _characters, _minutes, _dragAnchor;
    NSString *_format;
    NSOperationQueue *_writes;
    NSUInteger _projection, _edits;
    BOOL _installing, _reviewing;
    void (^_resolution)(BOOL);
}

- (instancetype)init {
    return [self initWithDefaults:NSUserDefaults.standardUserDefaults];
}

- (instancetype)initWithDefaults:(NSUserDefaults *)defaults {
    if ((self = [super init])) {
        _tabs = [NSMutableArray array];
        _pending = [NSMutableArray array];
        _defaults = defaults;
        _loads = [NSOperationQueue new];
        _loads.maxConcurrentOperationCount = 1;
        _loads.qualityOfService = NSQualityOfServiceUserInitiated;
    }
    return self;
}

- (BOOL)dirty { return _tab.editor.dirty; }
- (BOOL)hasChanges {
    for (JMDTab *tab in _tabs) if (tab.editor.dirty) return YES;
    return NO;
}
- (BOOL)multiple { return [_defaults boolForKey:@"multiTab"]; }
- (NSArray *)tabURLs { return [_tabs valueForKey:@"url"]; }
- (NSUInteger)currentIndex { return [_tabs indexOfObjectIdenticalTo:_tab]; }
- (NSURL *)pendingURL { return _pending.lastObject.pending; }
- (BOOL)appearanceOpen { return _panel && !_panel.hidden; }

- (void)cancelLoads {
    [self finishResolution:NO];
    [_loads cancelAllOperations];
    for (JMDTab *task in _pending) {
        jmd_fail(task.state,task.ticket);
        task.pending = nil;
        task.pendingKey = nil;
    }
    [_pending removeAllObjects];
}
- (BOOL)activateURL:(NSURL *)url {
    if (!_pending.count && !_tabs.count) return NO;
    NSURL *key = fileKey(url);
    for (JMDTab *task in _pending) {
        if (!task.pendingKey) task.pendingKey = fileKey(task.pending);
        if ([task.pendingKey isEqual:key]) return YES;
    }
    for (JMDTab *tab in _tabs) {
        if (!tab.key) tab.key = fileKey(tab.url);
        if (![tab.key isEqual:key]) continue;
        if (_saving || _reviewing || _window.attachedSheet || _text.hasMarkedText) return YES;
        if (!self.multiple) [self cancelLoads];
        [self selectTab:[_tabs indexOfObjectIdenticalTo:tab]];
        return YES;
    }
    return NO;
}
- (void)openURL:(NSURL *)url {
    if (_window.attachedSheet || _text.hasMarkedText || _saving || _reviewing) { NSBeep(); return; }
    if (!self.multiple && self.dirty) {
        if ([self activateURL:url]) return;
        [self reviewTabs:@[_tab] completion:^(BOOL ok) {
            if (ok) [self loadURL:url expectedRevision:0];
        }];
    } else [self loadURL:url expectedRevision:0];
}

// Manual refresh replaces only this tab, and only with the version the
// user accepted. A newer write must produce its own prompt.
- (void)loadURL:(NSURL *)url expectedRevision:(uint64_t)expected {
    if (!url.isFileURL || !url.fileSystemRepresentation) {
        [self showError:@"请选择本地 Markdown 文件。"];
        return;
    }
    if (!_style) _style = [[JMDStyle alloc] initWithDefaults:_defaults];
    if (expected && (!_tab || _tab.pending)) return;
    if (!expected && self.multiple && [self activateURL:url]) return;
    if (!expected && !self.multiple) [self cancelLoads];
    JMDTab *task = !expected && (self.multiple || !_tab) ? [JMDTab new] : _tab;
    uint64_t ticket = jmd_begin(task.state);
    task.ticket = ticket;
    task.pending = url;
    task.pendingKey = nil;
    [_pending addObject:task];
    if (!expected) _activatePending = YES;
    __weak JMDReader *weakSelf = self;
    __weak JMDTab *weakTab = task;
    JMDStyle *style = _style;
    [_loads addOperationWithBlock:^{
        @autoreleasepool {
            JMDDocument *doc = [JMDDocument new];
            doc.style = style;
            JMDLoad *loaded = prepare(doc,url,nil);
            dispatch_async(dispatch_get_main_queue(), ^{
                JMDReader *reader = weakSelf;
                JMDTab *tab = weakTab;
                BOOL current = reader && tab && tab.ticket == ticket && tab.pending;
                BOOL composing = current && reader->_tab == tab && reader.text.hasMarkedText;
                if (current && (composing || (expected && (reader->_tab != tab || reader.home ||
                        doc.revision != expected)))) {
                    if (loaded) jmd_accept(NULL,ticket,loaded,0);
                    jmd_fail(tab.state,ticket);
                    [reader->_pending removeObjectIdenticalTo:tab];
                    tab.pending = nil;
                    [tab.document.watch recheck];
                    [reader finishResolution:NO];
                    return;
                }
                NSUInteger anchor = expected && current ? reader.topOffset : 0;
                // The Rust side consumes the result even after cancellation.
                if (loaded && !jmd_accept(current ? tab.state : NULL, ticket, loaded,
                        current && tab == reader->_tab ? reader.displayAnchor : 0)) return;
                if (!current) return;
                [reader->_pending removeObjectIdenticalTo:tab];
                tab.pending = nil;
                if (!loaded) {
                    if (jmd_fail(tab.state,ticket)) [reader showError:doc.error];
                    return;
                }
                tab.url = url;
                tab.key = tab.pendingKey;
                if (expected) doc.collapsed = tab.document.collapsed;
                [reader->_text breakUndoCoalescing];
                tab.editor = nil;
                tab.document = doc;
                tab.source = expected && reader.showingSource;
                tab.anchor = expected ? MIN(anchor,tab.source ? [reader projectedSource:tab].length : doc.body.length) : jmd_resume(tab.state);
                tab.selection = NSMakeRange(tab.anchor,0);
                if (![reader->_tabs containsObject:tab]) [reader->_tabs addObject:tab];
                // Show the first usable window promptly. For a batch, avoid
                // laying out intermediate tabs, or stealing focus after the
                // user has selected a different document.
                if (expected || !reader->_active || (reader->_activatePending && !reader->_pending.count &&
                        !reader.text.hasMarkedText && !reader.window.attachedSheet)) {
                    [reader displayTab:tab];
                    if (expected) [reader finishResolution:YES];
                } else {
                    [reader rememberRecent:url];
                    [reader refreshTabs];
                }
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
    __weak JMDReader *weak = self;
    _text.onFind = ^(NSMenuItem *sender) { [weak find:sender]; };
    _text.drawsBackground = NO;
    _text.editable = NO;
    _text.selectable = YES;
    _text.usesFindBar = NO;
    _text.automaticLinkDetectionEnabled = NO;
    _text.automaticQuoteSubstitutionEnabled = NO;
    _text.automaticDashSubstitutionEnabled = NO;
    _text.automaticTextReplacementEnabled = NO;
    _text.automaticSpellingCorrectionEnabled = NO;
    _text.automaticDataDetectionEnabled = NO;
    _text.smartInsertDeleteEnabled = NO;
    _text.importsGraphics = NO;
    _text.textContainer.lineFragmentPadding = 0;
    _text.layoutManager.allowsNonContiguousLayout = YES;
    _text.layoutManager.delegate = _text;
    [_canvas addSubview:_scroll];

    _header = [JMDHeader new];
    _header.onSelectTab = ^(NSUInteger i) { [weak selectTab:i]; };
    _header.onCloseTab = ^(NSUInteger i) { [weak closeTab:i]; };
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
    _status.onPlacement = ^(BOOL top) { [weak setPreference:@"propertiesAtTop" value:top]; };
    _status.onSource = ^{ [weak showPropertiesSource]; };
    _notice = [JMDUpdateNotice new];
    _notice.onDetails = ^{ [weak compareVersions]; };
    _notice.onIgnore = ^{ [weak ignoreVersion]; };
    _notice.onUpdate = ^{ [weak updateFromDisk]; };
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
    for (NSView *view in @[_outline, _workspace, _status, _notice, _widthHint, _header, _header.exitPill])
        [_canvas addSubview:view];
    _canvas.onHover = ^(BOOL hover) { [weak revealHeader:hover]; };
    _canvas.onAppearanceChange = ^{
        dispatch_async(dispatch_get_main_queue(), ^{ [weak systemAppearanceChanged]; });
    };
    _window.onEscape = ^BOOL { return [weak escape]; };
    _window.onDragFeedback = ^(BOOL active) { [weak showDrop:active]; };
    _window.onFiles = ^(NSArray *files) {
        if ([NSApp.delegate isKindOfClass:JMDApplication.class])
            [(JMDApplication *)NSApp.delegate openFiles:files from:weak];
        else [weak openRelated:files.firstObject];
    };
    [_window registerForDraggedTypes:@[NSPasteboardTypeFileURL]];
    [_text unregisterDraggedTypes];
    NSNotificationCenter *events = NSNotificationCenter.defaultCenter;
    [events addObserver:self selector:@selector(scrolled:) name:NSViewBoundsDidChangeNotification object:_scroll.contentView];
    [events addObserver:self selector:@selector(updateInset:) name:NSViewFrameDidChangeNotification object:_scroll.contentView];
    _scroll.contentView.postsFrameChangedNotifications = YES;
    _scroll.contentView.postsBoundsChangedNotifications = YES;
    [events addObserver:self selector:@selector(updateWelcome:) name:@"JMDRecentChanged" object:_defaults];
    [events addObserver:self selector:@selector(settingsChanged:) name:JMDPreferencesChanged object:_defaults];
    [self applyColors];
    [self layout];
}

- (void)showHome:(id)sender {
    if (_text.hasMarkedText || _window.attachedSheet || _saving || _reviewing) { NSBeep(); return; }
    [self cancelLoads];
    if (!_window) {
        _style = [[JMDStyle alloc] initWithDefaults:_defaults];
        [self createWindow];
    }
    if (!_welcome) {
        _welcome = [JMDWelcome new];
        __weak JMDReader *weak = self;
        _welcome.onFile = ^{ [NSApp sendAction:@selector(choose:) to:NSApp.delegate from:weak]; };
        _welcome.onFolder = ^{ [weak chooseFolder:nil]; };
        _welcome.onRecent = ^(NSURL *url) { [weak openRelated:url]; };
        [_canvas addSubview:_welcome positioned:NSWindowBelow relativeTo:_workspace];
    }
    [self rememberTab];
    _home = YES;
    _panel.hidden = YES;
    [self endReadingTools];
    _focused = _revealed = _treeVisible = _canvas.focused = NO;
    [_canvas updateTrackingAreas];
    _window.title = @"JustMD";
    _window.representedURL = nil;
    _workspace.currentURL = nil;
    [self updateWelcome:nil];
    [self layout];
    [_window makeFirstResponder:_welcome];
    [_window makeKeyAndOrderFront:nil];
}
- (void)updateWelcome:(NSNotification *)note {
    if (_home) [_welcome updateStyle:_style paths:[_defaults stringArrayForKey:@"recent"] ?: @[]
                         showRecent:![_defaults boolForKey:@"hideRecent"]];
}
- (void)resumeDocument:(id)sender {
    if (_tab && _home) [self selectTab:self.currentIndex];
}

- (void)updateSample {
    if (!_home || !self.appearanceOpen) return;
    if (!_sample) {
        _sample = [JMDTextView scrollableTextView];
        _sample.drawsBackground = NO;
        _sample.hasVerticalScroller = YES;
        JMDTextView *view = _sample.documentView;
        view.drawsBackground = NO;
        view.editable = view.selectable = NO;
        view.textContainerInset = NSMakeSize(26,38);
        [view unregisterDraggedTypes];
        [_canvas addSubview:_sample positioned:NSWindowBelow relativeTo:_panel];
    }
    // A local type specimen doesn't open a session or touch recent files.
    NSMutableAttributedString *content = [NSMutableAttributedString new];
    void (^line)(NSString *, uint32_t) = ^(NSString *s, uint32_t flags) {
        [content appendAttributedString:[[NSAttributedString alloc] initWithString:s
            attributes:[self.style attributes:flags]]];
    };
    line(@"沿着海岸线散步\n",1);
    line(@"清晨六点，潮水刚退。我们沿着海岸往北走，沙滩上留下两行脚印。\n",0);
    line(@"从灯塔到旧码头\n",2);
    line(@"穿过松林，",0);
    line(@"白色灯塔",8);
    line(@"从树梢后面露出来。渔船停在避风的一侧，船舷上印着 ",0);
    line(@"North Bay",16);
    line(@"。\n",0);
    line(@"海风吹过栈桥，能听见缆绳轻轻敲着桅杆。\n",64);
    line(@"潮汐笔记\n",3);
    line(@"下一次低潮在 ",0);
    line(@"18:40",32);
    line(@"。回程前，记得给沿途的礁石拍一张照片。",0);
    [[_sample.documentView textStorage] setAttributedString:content];
}
- (void)toggleAppearance:(id)sender {
    BOOL close = self.appearanceOpen;
    NSUInteger anchor = _home ? 0 : self.topOffset;
    if (!_panel) {
        _panel = [JMDAppearancePanel new];
        __weak JMDReader *weak = self;
        _panel.onChange = ^(NSString *key, NSInteger value) { [weak setPreference:key value:value]; };
        _panel.onClose = ^{ [weak toggleAppearance:nil]; };
        [_canvas addSubview:_panel positioned:NSWindowBelow relativeTo:_header];
    }
    _panel.hidden = close;
    if (!close) {
        [_panel updateStyle:_style defaults:_defaults];
        [self updateSample];
    }
    [self layout];
    if (!_home) [self scrollTo:anchor];
    if (close) [_window makeFirstResponder:_home ? (NSView *)_welcome : _text];
    else [_panel focusCloseButton];
}
- (void)showDrop:(BOOL)visible {
    if (visible && !_overlay) {
        _overlay = [JMDDropOverlay new];
        [_canvas addSubview:_overlay];
    }
    _overlay.ink = _style.accent;
    _overlay.frame = NSMakeRect(0,0,NSWidth(_canvas.bounds),NSHeight(_canvas.bounds)-(_focused ? 0 : 38));
    _overlay.hidden = !visible;
}

- (void)refreshTabs {
    [_header setTabs:self.multiple ? self.tabURLs : @[] current:self.currentIndex];
    [self updateSaveIndicator];
}
- (void)selectTab:(NSUInteger)index {
    if (index >= _tabs.count) return;
    _activatePending = NO;
    if (_window.miniaturized) [_window deminiaturize:nil];
    if (_text.hasMarkedText || _window.attachedSheet || _saving || _reviewing) { NSBeep(); return; }
    if (_tabs[index] != _tab || _home) [self displayTab:_tabs[index]];
    else [_window makeKeyAndOrderFront:nil];
}
- (void)closeTab:(NSUInteger)index {
    if (index >= _tabs.count) return;
    if (_text.hasMarkedText || _window.attachedSheet || _saving || _reviewing) { NSBeep(); return; }
    JMDTab *tab = _tabs[index];
    if (tab.editor.dirty) {
        [self reviewTabs:@[tab] completion:^(BOOL ok) {
            if (ok) [self removeTab:tab];
        }];
    } else [self removeTab:tab];
}
- (void)removeTab:(JMDTab *)tab {
    NSUInteger index = [_tabs indexOfObjectIdenticalTo:tab];
    if (index == NSNotFound) return;
    BOOL active = _tab == tab;
    [_tabs removeObjectAtIndex:index];
    if (!active) { [self refreshTabs]; return; }
    if (_tabs.count) { [self selectTab:MIN(index,_tabs.count-1)]; return; }
    [self endReadingTools];
    _active = nil;
    _tab = nil;
    _showingSource = NO;
    _text.markup = nil;
    _text.editable = NO;
    _text.string = @"";
    [_outline setTitles:@[] levels:@[]];
    [self showHome:nil];
}
- (void)rememberTab {
    if (!_tab || _home) return;
    if (_showingSource) {
        [_text breakUndoCoalescing];
        _tab.editor.text = _text.string;
    }
    _tab.anchor = self.topOffset;
    _tab.selection = _text.selectedRange;
    _tab.source = _showingSource;
}
- (void)displayTab:(JMDTab *)tab {
    if (!_window) [self createWindow];
    if (_tab != tab) [self rememberTab];
    [_text breakUndoCoalescing];
    [self endReadingTools];
    if (_home) _panel.hidden = YES;
    _home = NO;
    _tab = tab;
    JMDDocument *doc = tab.document;
    NSURL *url = tab.url;
    _active = doc;
    _showingSource = tab.source;
    _text.markup = nil;
    if (doc.style != _style) [self restyle];
    else if (!doc.prepared) [doc.markup styleBody:doc.body style:_style width:_pageWidth];
    else [doc.markup resizeImages:doc.body width:_pageWidth view:nil];
    doc.prepared = YES;
    __weak JMDReader *weak = self;
    __weak JMDDocument *owner = doc;
    doc.markup.imageReady = ^(NSRange range) { [weak pictureLoaded:range document:owner]; };
    _window.title = url.lastPathComponent;
    _window.representedURL = url;
    _header.filename.stringValue = url.lastPathComponent;
    _header.filename.toolTip = url.path;
    _workspace.currentURL = url;
    if (NSWidth(_canvas.bounds)<768) _treeVisible = NO;
    [_outline setTitles:[doc.headings valueForKey:@"title"] levels:[doc.headings valueForKey:@"level"]];
    [self installText];
    [self updateStatistics];
    [self refreshTabs];
    [self layout];
    [_window makeFirstResponder:_text];
    [_window makeKeyAndOrderFront:nil];
    _text.selectedRange = tab.selection;
    [self scrollTo:tab.anchor];
    [self scrolled:nil];
    [self rememberRecent:url];
    doc.watch.onChange = ^{ [weak updateNotice]; };
    [doc.watch start:doc.revision];
    if (tab.editor.needsPreview) [self scheduleProjection];
}
- (void)rememberRecent:(NSURL *)url {
    NSMutableArray *recent = [[_defaults stringArrayForKey:@"recent"] mutableCopy] ?: [NSMutableArray array];
    [recent removeObject:url.path];
    [recent insertObject:url.path atIndex:0];
    [_defaults setObject:[recent subarrayWithRange:NSMakeRange(0, MIN(5, recent.count))] forKey:@"recent"];
    [NSNotificationCenter.defaultCenter postNotificationName:@"JMDRecentChanged" object:_defaults];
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
    _text.insertionPointColor = _style.foreground;
    _text.selectedTextAttributes = @{NSBackgroundColorAttributeName:[_style.accent colorWithAlphaComponent:.28]};
    _text.linkTextAttributes = @{NSCursorAttributeName:NSCursor.pointingHandCursor};
    [_findBar updateStyle:_style];
    _scroll.scrollerKnobStyle = _style.dark ? NSScrollerKnobStyleLight : NSScrollerKnobStyleDark;
}

- (void)restyle {
    _active.style = _style;
    _active.styles = [NSMutableDictionary dictionary];
    [_active.body beginEditing];
    jmd_restyle(_tab.state, (__bridge void *)_active, apply);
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
    if ([key isEqual:@"multiTab"] && !value && self.multiple) {
        NSArray *readers = [NSApp.delegate isKindOfClass:JMDApplication.class]
            ? [(JMDApplication *)NSApp.delegate readers] : @[self];
        [JMDReader reviewReaders:readers keepingCurrent:YES completion:^(BOOL ok) {
            if (ok && (![NSApp.delegate isKindOfClass:JMDApplication.class] ||
                [readers isEqual:[(JMDApplication *)NSApp.delegate readers]]))
                [self applyPreference:key value:value];
        }];
        return;
    }
    [self applyPreference:key value:value];
}
- (void)applyPreference:(NSString *)key value:(NSInteger)value {
    if ([key isEqual:@"width"]) [_defaults removeObjectForKey:@"customWidth"];
    [_defaults setInteger:value forKey:key];
    [NSNotificationCenter.defaultCenter postNotificationName:JMDPreferencesChanged object:_defaults userInfo:@{@"key":key}];
}

- (void)settingsChanged:(NSNotification *)note {
    NSString *key = note.userInfo[@"key"];
    if ([key isEqual:@"multiTab"]) {
        [self cancelLoads];
        if (!self.multiple) {
            [_tabs removeAllObjects];
            if (_tab) [_tabs addObject:_tab];
        }
        [self refreshTabs];
    }
    BOOL style = !key || [@[@"palette", @"fontSize", @"family", @"lineHeight", @"paragraph"] containsObject:key];
    BOOL reflow = style || [key isEqual:@"propertiesAtTop"] || [key isEqual:@"width"] || [key isEqual:@"customWidth"];
    NSUInteger top = reflow ? self.topOffset : 0;
    NSRange selection = _text.selectedRange;
    if (style) {
        _style = [[JMDStyle alloc] initWithDefaults:_defaults];
        if (_active && !_home) {
            [self restyle];
            if (_showingSource && !_text.hasMarkedText) {
                [_text.textStorage setAttributes:_style.sourceAttributes range:NSMakeRange(0,_text.string.length)];
                _text.typingAttributes = _style.sourceAttributes;
            }
            else if (!_showingSource) [_text.textStorage setAttributedString:_active.body];
            _text.selectedRange = selection;
        }
    }
    if (style || [key isEqual:@"paper"]) [self applyColors];
    if (self.appearanceOpen) [_panel updateStyle:_style defaults:_defaults];
    if (style || [key isEqual:@"hideRecent"]) [self updateWelcome:nil];
    if (style) [self updateSample];
    [self layout];
    if (reflow && !_home) [self scrollTo:top];
}

- (void)updateControls {
    _header.home = _home;
    [_header updateStyle:_style source:_showingSource focused:_focused tree:!_workspace.hidden];
    [self updateSaveIndicator];
    [_status setCount:_characters style:_style];
    [_status configure:_active.fields ?: @[] atTop:[_defaults boolForKey:@"propertiesAtTop"] source:_showingSource];
    _status.detail = [NSString stringWithFormat:@"约 %lu 分钟\n%@\n正文宽度  %ld px\n.%@ · %@",_minutes,
        _showingSource ? @"源码编辑" : @"预览模式", (long)_pageWidth, _tab.url.pathExtension ?: @"md", _format ?: @""];
}

- (void)updateInset:(NSNotification *)note {
    if (!_pageWidth) return;
    CGFloat inset = MAX(12, (NSWidth(_scroll.contentView.bounds)-_pageWidth)/2);
    BOOL show = !_home && !_showingSource && _active.fields.count && [_defaults boolForKey:@"propertiesAtTop"];
    BOOL finding = _findBar && !_findBar.hidden;
    CGFloat y = finding ? 52 : 42;
    if (show) {
        if (!_properties) {
            _properties = [JMDProperties new];
            _properties.onPlacement = _status.onPlacement;
            _properties.onSource = _status.onSource;
            __weak JMDReader *weak = self;
            _properties.onToggle = ^(BOOL expanded) { [weak expandProperties:expanded]; };
            [_text addSubview:_properties];
        }
        [_properties updateStyle:_style fields:_active.fields];
        if (_properties.expanded == _active.collapsed) _properties.expanded = !_active.collapsed;
        CGFloat cap = MAX(78,floor(NSHeight(_scroll.contentView.bounds)*.45));
        CGFloat h = MIN(cap,[_properties heightForWidth:_pageWidth]);
        _properties.frame = NSMakeRect(floor(inset),finding ? 54 : 20,_pageWidth,h);
        y = NSMaxY(_properties.frame)+16;
    }
    _properties.hidden = !show;
    if (!NSEqualSizes(_text.textContainerInset,NSMakeSize(inset,y)))
        _text.textContainerInset = NSMakeSize(inset,y);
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
    BOOL panel = self.appearanceOpen;
    // In a narrow window keep the sample above the scrollable controls.
    CGFloat base = 0;
    if (panel) {
        CGFloat h = narrow ? floor(MIN(300,available*.45)) : MIN(490,available-16);
        _panel.frame = NSMakeRect(8,narrow ? 8 : available-h-8,narrow ? width-16 : 360,h);
        if (narrow) base = NSMaxY(_panel.frame)+8;
    }
    CGFloat left = narrow ? 46 : (panel ? NSMaxX(_panel.frame)+24 : 196), right = narrow ? 46 : 64;
    CGFloat maxWidth = MIN(2200, width-left-right);
    CGFloat preferred = [_defaults integerForKey:@"customWidth"] ?: [_defaults integerForKey:@"width"] ?: 760;
    CGFloat previous = _pageWidth;
    _pageWidth = MIN(maxWidth, MAX(460, _dragWidth ?: preferred));
    _pageLeft = floor(MAX(left,(width-_pageWidth)/2));
    CGFloat scrollLeft = MAX(0, 2*_pageLeft+_pageWidth-width);
    // Keep the last visible line above the dock if the gutter cannot fit
    // both pills. An incoming notice never changes the viewport.
    _status.hidden = _home || panel || (_focused ? ![_defaults boolForKey:@"focusStatus"] : [_defaults boolForKey:@"hideStatus"]);
    BOOL dock = narrow || _treeVisible || _pageLeft < 390;
    CGFloat bottom = base+(dock && !_status.hidden ? 44 : 0);
    NSRect frame = NSMakeRect(scrollLeft,bottom,width-scrollLeft,available-bottom);
    if (!NSEqualRects(frame,_scroll.frame)) {
        _scroll.frame = frame;
        [_scroll tile];
    }
    [self updateInset:nil];
    if (_active && !_home && previous != _pageWidth) {
        [_active.markup resizeImages:_active.body width:_pageWidth
            view:_text.markup == _active.markup ? _text.textStorage : nil];
    }
    _paper.hidden = _home || ![_defaults boolForKey:@"paper"];
    _paper.frame = NSMakeRect(_pageLeft-20,-2,_pageWidth+40,available+3);
    _treeLimit = narrow ? MIN(460,width-44) : MIN(460,_pageLeft-16);
    CGFloat treeWidth = MIN(_treeLimit, MAX(180, [_defaults integerForKey:@"treeWidth"] ?: 240));
    _workspace.hidden = !_treeVisible || _focused || panel;
    _workspace.frame = NSMakeRect(0,0,treeWidth,available);
    if (narrow && !_workspace.hidden) _status.hidden = YES;
    [_status setFrameOrigin:NSMakePoint(14+(_workspace.hidden ? 0 : treeWidth),14)];
    _outline.frame = NSMakeRect(width-262,base+16,240,available-32-base);
    NSInteger mode = [_defaults integerForKey:@"outline"];
    if (_focused) mode = [_defaults boolForKey:@"focusOutline"] ? (mode == 2 ? 0 : mode) : 2;
    if (_outline.mode != mode) {
        _outline.mode = mode;
        [self scrolled:nil];
    }
    _grips[0].frame = NSMakeRect(_pageLeft-12,0,8,available);
    _grips[1].frame = NSMakeRect(_pageLeft+_pageWidth+3,0,8,available);
    _scroll.hidden = _home;
    _outline.hidden = _home;
    for (NSView *grip in _grips) grip.hidden = _home || panel;
    BOOL sample = _home && panel;
    _welcome.hidden = !_home || sample;
    CGFloat start = narrow || _workspace.hidden ? 0 : treeWidth;
    _welcome.frame = NSMakeRect(start,0,width-start,available);
    _window.backgroundColor = (!_home || sample) && [_defaults boolForKey:@"paper"] ? _style.desk : _style.background;
    _sample.hidden = !sample;
    if (sample) {
        CGFloat margin = narrow ? 12 : NSMaxX(_panel.frame)+20;
        CGFloat space = width-margin-16;
        CGFloat page = MIN(_pageWidth+52,space);
        _sample.frame = NSMakeRect(floor(margin+(space-page)/2),12+base,page,available-24-base);
        _sample.wantsLayer = YES;
        _sample.layer.backgroundColor = _style.background.CGColor;
    }
    _widthHint.frame = NSMakeRect(floor(_pageLeft+_pageWidth/2)-45,available-32,90,24);
    [self updateControls];
    [self positionFind];
    [self updateNotice];
}
- (void)windowDidBecomeKey:(NSNotification *)note { [_active.watch check]; }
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
    if (visible && self.appearanceOpen) [self toggleAppearance:nil];
    if (visible && _focused) [self toggleFocus:nil];
    _treeVisible = visible;
    [self layout];
    if (!visible) [_window makeFirstResponder:_home ? (NSView *)_welcome : _text];
}
- (void)chooseFolder:(id)sender { [_workspace chooseFolder:_window]; }
- (void)toggleTree:(id)sender {
    if (self.appearanceOpen) [self toggleAppearance:nil];
    if (!_workspace.rootURL) [self chooseFolder:nil];
    else [self showTree:!_treeVisible];
}
- (void)openRelated:(NSURL *)url {
    if ([NSApp.delegate isKindOfClass:JMDApplication.class]) [(JMDApplication *)NSApp.delegate open:url replacing:self];
    else [self openURL:url];
}
- (BOOL)escape {
    if ([_status escape]) return YES;
    if (_findBar && !_findBar.hidden) [_findBar dismiss];
    else if (self.appearanceOpen) [self toggleAppearance:nil];
    else if (_home && [_welcome escape]) return YES;
    else if (_focused) [self toggleFocus:nil];
    else if (_treeVisible && NSWidth(_canvas.bounds) < 768) [self showTree:NO];
    else return NO;
    return YES;
}
- (void)toggleFocus:(id)sender {
    if (_home) return;
    if (self.appearanceOpen) [self toggleAppearance:nil];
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
    if (_home || !_active || _updatingRail || !_text.string.length) return;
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
// A discard decision authorizes only the pending action. Until every
// document has been reviewed the original tabs and undo stacks stay intact.
- (void)reviewTabs:(NSArray<JMDTab *> *)tabs completion:(void (^)(BOOL))done {
    if (_saving || _reviewing || _window.attachedSheet || _text.hasMarkedText) { done(NO); return; }
    [self cancelLoads];
    NSUInteger serial = _edits;
    _reviewing = YES;
    [self reviewNext:tabs index:0 completion:^(BOOL ok) {
        self->_reviewing = NO;
        done(ok && self->_edits == serial && !self.text.hasMarkedText);
    }];
}
- (void)reviewNext:(NSArray<JMDTab *> *)tabs index:(NSUInteger)index completion:(void (^)(BOOL))done {
    while (index < tabs.count && !tabs[index].editor.dirty) index++;
    if (index == tabs.count) { done(YES); return; }
    JMDTab *tab = tabs[index];
    if (_tab != tab || _home) [self displayTab:tab];
    [_window makeKeyAndOrderFront:nil];
    NSAlert *alert = [NSAlert new];
    alert.messageText = [NSString stringWithFormat:@"是否保存对「%@」的修改？",tab.url.lastPathComponent];
    alert.informativeText = @"不保存将丢弃当前修改。取消可返回文档继续编辑。";
    [alert addButtonWithTitle:@"保存"];
    [alert addButtonWithTitle:@"取消"].keyEquivalent = @"\e";
    [alert addButtonWithTitle:@"不保存"].hasDestructiveAction = YES;
    [alert beginSheetModalForWindow:_window completionHandler:^(NSModalResponse result) {
        void (^next)(BOOL) = ^(BOOL ok) {
            if (ok) [self reviewNext:tabs index:index+1 completion:done];
            else done(NO);
        };
        if (result == NSAlertFirstButtonReturn) {
            self->_resolution = next;
            [self writeToCopy:nil expected:tab.document.revision];
        } else next(result == NSAlertThirdButtonReturn);
    }];
}
+ (void)reviewReaders:(NSArray<JMDReader *> *)readers keepingCurrent:(BOOL)keep completion:(void (^)(BOOL))done {
    // Other windows remain interactive while a sheet is open. An edit
    // there invalidates earlier discard approvals, including on Cmd+Q.
    NSMutableArray *validate = [NSMutableArray array];
    for (JMDReader *reader in readers) {
        NSUInteger serial = reader->_edits;
        JMDTab *retained = reader->_tab;
        NSArray *tabs = reader->_tabs.copy;
        [validate addObject:[^BOOL{
            return !reader.saving && !reader.text.hasMarkedText && !reader->_reviewing &&
                reader->_edits == serial && [reader->_tabs isEqualToArray:tabs] &&
                (!keep || retained == reader->_tab);
        } copy]];
    }
    [self reviewWindow:0 readers:readers keep:keep completion:^(BOOL ok) {
        for (BOOL (^valid)(void) in validate) if (!valid()) { done(NO); return; }
        done(ok);
    }];
}
+ (void)reviewWindow:(NSUInteger)index readers:(NSArray<JMDReader *> *)readers keep:(BOOL)keep
          completion:(void (^)(BOOL))done {
    if (index == readers.count) { done(YES); return; }
    JMDReader *reader = readers[index];
    JMDTab *current = reader->_tab;
    BOOL home = reader.home;
    NSMutableArray *tabs = reader->_tabs.mutableCopy;
    if (keep && current) [tabs removeObjectIdenticalTo:current];
    [reader reviewTabs:tabs completion:^(BOOL ok) {
        if (!ok) { done(NO); return; }
        if (keep && current && reader->_tab != current) {
            [reader displayTab:current];
            if (home) [reader showHome:nil];
        }
        [self reviewWindow:index+1 readers:readers keep:keep completion:done];
    }];
}
- (BOOL)windowShouldClose:(NSWindow *)sender {
    if (_saving || _reviewing || _text.hasMarkedText || sender.attachedSheet) { NSBeep(); return NO; }
    if (!self.hasChanges) return YES;
    [self reviewTabs:_tabs.copy completion:^(BOOL ok) {
        if (ok) [sender close];
    }];
    return NO;
}

- (void)windowWillClose:(NSNotification *)note {
    [NSNotificationCenter.defaultCenter removeObserver:self];
    if (!_window.zoomed && !(_window.styleMask & NSWindowStyleMaskFullScreen)) [_window saveFrameUsingName:@"NativeReader"];
    [self cancelLoads];
    [self endReadingTools];
    _notice = nil;
    _properties = nil;
    _findBar = nil;
    [_tabs removeAllObjects];
    _tab = nil;
    _panel = nil;
    _welcome = nil;
    _overlay = nil;
    _sample = nil;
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
    return _showingSource ? jmd_map(_tab.state, self.topOffset, false, false) : self.topOffset;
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
    if (!owner) return;
    [owner.markup refreshPicture:range body:owner.body width:_pageWidth];
    if (owner != _active || _showingSource) return;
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
    jmd_resolve_link(_tab.state, [link unsignedIntegerValue], &result, resolved);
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
    if (view == _text) [_text.markup showImageAt:index inView:view anchor:rect];
}

- (void)copyCode:(id)sender {
    if (_home) return;
    if (![_text copyCodeAt:_text.selectedRange.location to:NSPasteboard.generalPasteboard]) NSBeep();
}

- (NSString *)projectedSource:(JMDTab *)tab {
    if (!tab) return @"";
    NSMutableString *source = [NSMutableString new];
    jmd_source(tab.state,(__bridge void *)source,copyText);
    return source.copy;
}
- (NSString *)sourceText {
    if (_showingSource && !_home) return _text.string.copy;
    return _tab.editor.text ?: [self projectedSource:_tab];
}

- (NSUndoManager *)undoManagerForTextView:(NSTextView *)view {
    return view == _text && _showingSource && !_home ? _tab.editor.undo : nil;
}
- (void)installText {
    _installing = YES;
    _text.markup = nil;
    if (_showingSource && !_tab.editor)
        _tab.editor = [[JMDSourceSession alloc] initWithOriginal:[self projectedSource:_tab]];
    _text.editable = _showingSource;
    _text.richText = !_showingSource;
    _text.allowsUndo = _showingSource;
    _text.sourceLineBreak = _showingSource ? _tab.editor.lineBreak : nil;
    if (_showingSource) {
        [_text.textStorage setAttributedString:[[NSAttributedString alloc] initWithString:_tab.editor.text
            attributes:_style.sourceAttributes]];
        _text.typingAttributes = _style.sourceAttributes;
    } else {
        [_text.textStorage setAttributedString:_active.body];
        _text.markup = _active.markup;
    }
    _installing = NO;
}
- (void)updateSaveIndicator {
    _window.documentEdited = self.hasChanges;
    if (!_home && _tab.url) {
        NSString *name = _tab.url.lastPathComponent;
        _header.filename.stringValue = self.dirty && NSWidth(_canvas.bounds)<744 ?
            [@"● " stringByAppendingString:name] : name;
    }
    NSMutableIndexSet *dirty = [NSMutableIndexSet indexSet];
    for (NSUInteger i=0;i<_tabs.count;i++) if (_tabs[i].editor.dirty) [dirty addIndex:i];
    [_header setDirtyTabs:dirty saving:_saving dirty:self.dirty];
}
- (void)updateStatistics {
    NSMutableString *format = [NSMutableString new];
    jmd_status(_tab.state,&_characters,&_minutes,(__bridge void *)format,copyText);
    _format = format.copy;
}

- (void)textDidChange:(NSNotification *)notification {
    if (_installing || notification.object != _text || !_showingSource || _home) return;
    // A user can type while a replacement is being read. Acknowledging
    // discard before the read is not consent to discard these new edits.
    if (_tab.pending) [self cancelLoads];
    _edits++;
    [_tab.editor changed:_text.string];
    [self updateSaveIndicator];
    [self updateNotice];
    if (!_text.hasMarkedText) [_findBar refresh];
    [self scheduleProjection];
}
- (void)scheduleProjection {
    NSUInteger request = ++_projection;
    __weak JMDReader *weak = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,420*NSEC_PER_MSEC),dispatch_get_main_queue(), ^{
        JMDReader *owner = weak;
        if (!owner || owner->_projection != request || !owner->_tab.editor.needsPreview) return;
        if (owner.text.hasMarkedText) { [owner scheduleProjection]; return; }
        [owner projectSource:NO];
    });
}

// Work on an immutable string without touching the typing storage or its
// undo stack. Only the latest projection for the visible tab may publish.
- (void)projectSource:(BOOL)switchToPreview {
    if (_tab.pending || !_showingSource || _home || _text.hasMarkedText) return;
    NSUInteger request = ++_projection;
    NSString *snapshot = self.sourceText;
    NSURL *url = _tab.url;
    JMDDocument *doc = [JMDDocument new];
    doc.style = _style;
    doc.bom = _active.bom;
    doc.revision = _active.revision;
    __weak JMDReader *weak = self;
    [_loads addOperationWithBlock:^{
        @autoreleasepool {
            JMDLoad *loaded = prepare(doc,url,snapshot);
            dispatch_async(dispatch_get_main_queue(), ^{
                JMDReader *owner = weak;
                if (!owner || request != owner->_projection || owner->_tab.pending || owner.text.hasMarkedText) {
                    if (loaded) jmd_accept(NULL,0,loaded,0);
                    return;
                }
                if (!loaded) {
                    if (switchToPreview) [owner editingError:doc.error];
                    return;
                }
                JMDTab *tab = owner->_tab;
                if (!jmd_accept(tab.state,jmd_begin(tab.state),loaded,0)) return;
                doc.watch = tab.document.watch;
                doc.collapsed = tab.document.collapsed;
                doc.revision = tab.document.revision;
                tab.editor.needsPreview = NO;
                tab.editor.text = snapshot;
                tab.document = owner->_active = doc;
                __weak JMDDocument *content = doc;
                doc.markup.imageReady = ^(NSRange range) { [weak pictureLoaded:range document:content]; };
                [owner.outline setTitles:[doc.headings valueForKey:@"title"] levels:[doc.headings valueForKey:@"level"]];
                [owner updateStatistics];
                [owner updateControls];
                [owner scrolled:nil];
                if (switchToPreview) [owner toggleSource:nil];
            });
        }
    }];
}
- (void)copySource:(id)sender {
    if (!_active || _home) return;
    [NSPasteboard.generalPasteboard clearContents];
    [NSPasteboard.generalPasteboard setString:self.sourceText forType:NSPasteboardTypeString];
}

- (void)toggleSource:(id)sender {
    if (!_active || _home || _text.hasMarkedText || _window.attachedSheet || _tab.pending) return;
    if (_showingSource && _tab.editor.needsPreview) { [self projectSource:YES]; return; }
    [_text breakUndoCoalescing];
    BOOL source = !_showingSource;
    NSRange selection = _text.selectedRange;
    NSUInteger top = self.topOffset;
    NSUInteger anchor = top ? jmd_map(_tab.state, top, source, false) : 0;
    NSUInteger start = jmd_map(_tab.state, selection.location, source, false);
    NSUInteger end = selection.length ? jmd_map(_tab.state, NSMaxRange(selection), source, true) : start;
    if (!source && !_active.prepared) {
        if (_active.style != _style) [self restyle];
        else [_active.markup styleBody:_active.body style:_style width:_pageWidth];
        _active.prepared = YES;
    }
    _showingSource = source;
    _tab.source = source;
    [self installText];
    [self layout];
    [_findBar refresh];
    start = MIN(start, _text.string.length);
    _text.selectedRange = NSMakeRange(start, MAX(start, MIN(end, _text.string.length)) - start);
    [self scrollTo:anchor];
    if (selection.length) [_text scrollRangeToVisible:_text.selectedRange];
    [self scrolled:nil];
    [_window makeFirstResponder:_text];
}

- (void)toggleOutline:(id)sender {
    if (_home) return;
    if (_focused) [self setPreference:@"focusOutline" value:![_defaults boolForKey:@"focusOutline"]];
    else [self setPreference:@"outline" value:_outline.mode == 1 ? 0 : 1];
}
- (void)jumpToHeading:(NSInteger)index {
    if (index < 0 || index >= (NSInteger)_active.headings.count) return;
    JMDHeading *item = _active.headings[index];
    NSUInteger offset = _showingSource ? item.source : item.display;
    _text.selectedRange = NSMakeRange(MIN(offset,_text.string.length), 0);
    [self scrollTo:offset];
    _outline.currentIndex = index;
    [_window makeFirstResponder:_text];
}

- (void)endReadingTools {
    _projection++;
    [_status escape];
    [_findBar dismiss];
    [_comparison close];
    _comparison = nil;
    [_active.watch stop];
}
- (void)expandProperties:(BOOL)expanded {
    NSUInteger anchor = self.topOffset;
    _active.collapsed = !expanded;
    [self updateInset:nil];
    [self scrollTo:anchor];
}
- (void)showPropertiesSource {
    [_status escape];
    [_findBar dismiss];
    if (!_showingSource) [self toggleSource:nil];
    _text.selectedRange = NSMakeRange(0,0);
    [self scrollTo:0];
    [_window makeFirstResponder:_text];
}
- (void)findVisibilityChanged {
    CGFloat before = _text.textContainerOrigin.y;
    CGFloat top = NSMinY(_text.visibleRect);
    [self updateInset:nil];
    if (top >= before) [_text scrollPoint:NSMakePoint(0,top+_text.textContainerOrigin.y-before)];
}
- (void)positionFind {
    CGFloat width = NSWidth(_canvas.bounds);
    CGFloat y = NSHeight(_canvas.bounds) - (_header.hidden ? 0 : 38);
    CGFloat right = _focused ? 78 : 12;
    CGFloat w = MIN(322,width-right-8);
    _findBar.frame = NSMakeRect(width-w-right,y-46,w,40);
}
- (void)find:(id)sender {
    if (_home || !_active || _window.attachedSheet) return;
    if (!_findBar) {
        _findBar = [JMDFindBar new];
        _findBar.reader = _text;
        __weak JMDReader *weak = self;
        _findBar.onVisibilityChange = ^{ [weak findVisibilityChanged]; };
        _text.documentFind = _findBar;
        [_findBar updateStyle:_style];
        [_canvas addSubview:_findBar positioned:NSWindowBelow relativeTo:_header];
        [self positionFind];
    }
    if ([sender isKindOfClass:NSButton.class] && !_findBar.hidden) { [_findBar dismiss]; return; }
    [_status escape];
    NSInteger direction = [sender isKindOfClass:NSMenuItem.class] ? [sender tag] : 0;
    if (direction) [_findBar move:direction];
    else [_findBar open];
}

- (void)updateNotice {
    JMDFileWatch *watch = _active.watch;
    [_comparison revisionChanged];
    CGFloat width = NSWidth(_canvas.bounds);
    _notice.hidden = !watch.changed || _home || self.appearanceOpen || (!_workspace.hidden && width<768);
    if (_notice.hidden) return;
    _notice.dirty = self.dirty;
    [_notice updateStyle:_style error:watch.error];
    CGFloat x = _status.hidden ? NSMinX(_status.frame) : NSMaxX(_status.frame)+8;
    BOOL stack = x + NSWidth(_notice.frame) > width-12;
    [_notice setFrameOrigin:NSMakePoint(stack ? NSMinX(_status.frame) : x,stack ? 48 : 12)];
}
- (void)editingError:(NSString *)message {
    NSAlert *alert = [NSAlert new];
    alert.messageText = @"未能完成操作";
    alert.informativeText = message ?: @"当前修改仍保留在窗口中。";
    [alert beginSheetModalForWindow:_window completionHandler:nil];
}

// Only the action that began this review may resume a pending close. A
// successful copy is deliberately not a save of the current document.
- (void)finishResolution:(BOOL)ok {
    void (^done)(BOOL) = _resolution;
    _resolution = nil;
    if (done) done(ok);
}
- (void)saveDocument:(id)sender {
    if (_reviewing || _saving || _home || !_active || _window.attachedSheet) return;
    [self writeToCopy:nil expected:_active.revision];
}
- (void)saveDocumentAs:(id)sender {
    if (_reviewing || _saving || _home || !_active || _text.hasMarkedText || _window.attachedSheet) return;
    [self chooseCopy];
}
- (void)chooseCopy {
    NSSavePanel *panel = [NSSavePanel savePanel];
    panel.title = @"另存 Markdown 副本";
    panel.message = @"请选择新文件名。当前窗口会继续编辑原文件，已有文件不会被覆盖。";
    panel.directoryURL = _tab.url.URLByDeletingLastPathComponent;
    NSString *name = _tab.url.lastPathComponent;
    panel.nameFieldStringValue = [[name.stringByDeletingPathExtension stringByAppendingString:@" - 副本"]
        stringByAppendingPathExtension:name.pathExtension];
    panel.allowedContentTypes = @[[UTType typeWithFilenameExtension:@"md"],[UTType typeWithFilenameExtension:@"markdown"]];
    [panel beginSheetModalForWindow:_window completionHandler:^(NSModalResponse response) {
        if (response == NSModalResponseOK && panel.URL) [self writeToCopy:panel.URL expected:0];
        else [self finishResolution:NO];
    }];
}
- (void)writeToCopy:(NSURL *)copy expected:(uint64_t)expected {
    if (_saving || !_active || _home || _pending.count || _text.hasMarkedText) {
        NSBeep();
        [self finishResolution:NO];
        return;
    }
    if (!copy && !self.dirty && expected == _active.revision) {
        // A clean tab may still have an ignored external revision. Check
        // explicitly without rewriting an unchanged file or its timestamp.
        JMDFileWatch *watch = _active.watch;
        NSUInteger serial = _edits;
        [watch recheckThen:^{
            if (self->_active.watch != watch || self.home || self->_edits != serial ||
                self.saving || self.window.attachedSheet || self.text.hasMarkedText) return;
            if (watch.revision != expected) [self showComparison:YES];
            else [self finishResolution:YES];
        }];
        return;
    }
    [_text breakUndoCoalescing];
    NSString *snapshot = self.sourceText;
    _saving = YES;
    [self updateSaveIndicator];
    if (!_writes) {
        _writes = [NSOperationQueue new];
        _writes.maxConcurrentOperationCount = 1;
        _writes.qualityOfService = NSQualityOfServiceUserInitiated;
    }
    JMDTab *tab = _tab;
    JMDWriteSource(_writes,tab.url,snapshot,_active.bom,expected,copy,^(uint64_t revision, NSString *error) {
        self->_saving = NO;
        [self updateSaveIndicator];
        if (!self.window || tab != self->_tab) { [self finishResolution:NO]; return; }
        if (error) {
            [self editingError:error];
            [self finishResolution:NO];
        } else if (copy) {
            [self showCopyFeedback:copy];
            [self finishResolution:NO];
        } else if (!revision) {
            [self showComparison:YES];
        } else {
            // More typing may have arrived after the snapshot was taken.
            NSString *live = self.showingSource ? self.text.string : tab.editor.text;
            [tab.editor saved:snapshot live:live];
            if (self.showingSource) self.text.sourceLineBreak = tab.editor.lineBreak;
            tab.document.revision = revision;
            [tab.document.watch resetBaseline:revision];
            [self updateSaveIndicator];
            [self finishResolution:!tab.editor.dirty];
        }
    });
}
- (void)showCopyFeedback:(NSURL *)url {
    NSTextField *label = [NSTextField labelWithString:[@"已另存副本 · " stringByAppendingString:url.lastPathComponent]];
    label.textColor = _style.background;
    label.alignment = NSTextAlignmentCenter;
    label.font = [NSFont systemFontOfSize:12 weight:NSFontWeightMedium];
    label.lineBreakMode = NSLineBreakByTruncatingMiddle;
    CGFloat width = MIN(NSWidth(_canvas.bounds)-32,label.intrinsicContentSize.width+24);
    NSView *pill = [[NSView alloc] initWithFrame:NSMakeRect(floor((NSWidth(_canvas.bounds)-width)/2),52,width,29)];
    pill.wantsLayer = YES;
    pill.autoresizingMask = NSViewMinXMargin | NSViewMaxXMargin;
    pill.layer.cornerRadius = 14;
    pill.layer.backgroundColor = _style.foreground.CGColor;
    label.frame = NSMakeRect(9,6,width-18,17);
    [pill addSubview:label];
    [_canvas addSubview:pill];
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,3*NSEC_PER_SEC),dispatch_get_main_queue(),^{
        [pill removeFromSuperview];
    });
}
- (void)compareVersions {
    if (!_notice.hidden && !_saving && !_text.hasMarkedText) [self showComparison:NO];
}
- (void)showComparison:(BOOL)conflict {
    if (_window.attachedSheet || _tab.pending) { [self finishResolution:NO]; return; }
    [_status escape];
    _comparison = [JMDComparison new];
    _comparison.dirty = self.dirty;
    _comparison.conflict = conflict;
    _comparison.onIgnore = _notice.onIgnore;
    _comparison.onUpdate = _notice.onUpdate;
    __weak JMDReader *weak = self;
    _comparison.onOverwrite = ^{ [weak overwriteVersion]; };
    _comparison.onCopy = ^{
        [weak.comparison close];
        [weak chooseCopy];
    };
    _comparison.onClose = ^{ [weak finishResolution:NO]; };
    [_comparison showIn:_window url:_tab.url watch:_active.watch style:_style text:self.sourceText source:_showingSource];
}
- (void)ignoreVersion {
    [_comparison close];
    _comparison = nil;
    [_active.watch ignore];
}
- (void)confirmAction:(NSString *)action message:(NSString *)message perform:(dispatch_block_t)perform {
    NSAlert *alert = [NSAlert new];
    alert.messageText = [NSString stringWithFormat:@"确认%@「%@」？",action,_tab.url.lastPathComponent];
    alert.informativeText = message;
    [alert addButtonWithTitle:@"取消"].keyEquivalent = @"\e";
    [alert addButtonWithTitle:action].hasDestructiveAction = YES;
    [alert beginSheetModalForWindow:_window completionHandler:^(NSModalResponse result) {
        if (result == NSAlertSecondButtonReturn) perform();
        else [self finishResolution:NO];
    }];
}
- (void)overwriteVersion {
    uint64_t expected = _comparison.revision;
    if (!_comparison.ready || !expected || _comparison.stale || _saving) return;
    [_comparison close];
    _comparison = nil;
    if (expected == _active.revision) { [self writeToCopy:nil expected:expected]; return; }
    [self confirmAction:@"覆盖更新" message:@"将用当前编辑内容替换对比中显示的源文件版本。若文件再次变化，会重新对比。"
        perform:^{ [self writeToCopy:nil expected:expected]; }];
}
- (void)updateFromDisk {
    if (_text.hasMarkedText || _saving || _tab.pending) return;
    BOOL comparing = _comparison.sheet != nil;
    if (comparing && (!_comparison.ready || _comparison.stale)) return;
    uint64_t expected = comparing ? _comparison.revision : _active.watch.revision;
    if (!expected || expected == _active.revision || (!comparing && !_active.watch.changed)) return;
    [_comparison close];
    _comparison = nil;
    if (self.dirty) {
        [self confirmAction:@"抛弃当前修改" message:@"未保存的编辑和撤销记录将被丢弃，窗口将显示所选的源文件版本。"
            perform:^{ [self loadURL:self->_tab.url expectedRevision:expected]; }];
    } else [self loadURL:_tab.url expectedRevision:expected];
}

- (void)showError:(NSString *)message {
    NSAlert *alert = [NSAlert new];
    alert.messageText = @"无法打开文档";
    alert.informativeText = message;
    if (_window) [alert beginSheetModalForWindow:_window completionHandler:nil];
    else if (_pending.count) {
        [alert runModal];
    } else {
        [alert runModal];
        if (self.didClose) self.didClose(self);
    }
}
@end
