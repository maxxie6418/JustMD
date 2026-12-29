#import "Reader.h"
#import "Core.h"
#import "Editing.h"
#import "Instant.h"
#import "Recovery.h"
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
@property(nonatomic) BOOL prepared, collapsed, bom, obsidian, interactiveTables;
@property(nonatomic) NSMutableArray<NSDictionary *> *fields;
@property(nonatomic) uint64_t revision;
@property(nonatomic) JMDFileWatch *watch;
@end

@implementation JMDDocument
@end

static NSString *const JMDPreferencesChanged = @"JMDPreferencesChanged";
static NSString *const JMDReadingPositions = @"readingPositionsV1";

static NSDictionary *attributes(JMDDocument *doc, uint32_t flags) {
    if (!doc.styles[@(flags)]) doc.styles[@(flags)] = [doc.style attributes:flags];
    return doc.styles[@(flags)];
}

static void apply(void *ctx, size_t start, size_t length, uint32_t flags) {
    JMDDocument *doc = (__bridge JMDDocument *)ctx;
    [doc.body setAttributes:attributes(doc, flags) range:NSMakeRange(start, length)];
}

static void property(void *ctx, JMDBytes key, JMDBytes value, uint8_t kind) {
    JMDDocument *doc = (__bridge JMDDocument *)ctx;
    [doc.fields addObject:@{@"key":JMDString(key.data,key.length), @"value":JMDString(value.data,value.length), @"kind":@(kind)}];
}

static void append(void *ctx, const uint8_t *bytes, size_t len, uint32_t flags) {
    JMDDocument *doc = (__bridge JMDDocument *)ctx;
    [doc.body appendAttributedString:[[NSAttributedString alloc] initWithString:JMDString(bytes, len)
        attributes:attributes(doc, flags)]];
}

static void fail(void *ctx, const uint8_t *bytes, size_t len) {
    ((__bridge JMDDocument *)ctx).error = JMDString(bytes, len);
}

static void copyText(void *ctx, const uint8_t *bytes, size_t len) {
    [(__bridge NSMutableString *)ctx appendString:JMDString(bytes, len)];
}

static void heading(void *ctx, const uint8_t *bytes, size_t len, uint8_t level,
                    size_t display, size_t source) {
    JMDHeading *item = [JMDHeading new];
    item.title = JMDString(bytes, len);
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
                (JMDBytes){text.bytes,text.length},doc.bom,doc.revision,doc.obsidian,(__bridge void *)doc,append,heading,fail);
        } else doc.error = @"源码无法转换为 UTF-8。";
    } else {
        doc.watch = [[JMDFileWatch alloc] initWithURL:url];
        loaded = jmd_load(url.fileSystemRepresentation,doc.obsidian,(__bridge void *)doc,append,heading,fail);
    }
    [doc.body endEditing];
    if (loaded) {
        doc.markup = [[JMDMarkup alloc] initWithLoad:loaded interactiveTables:doc.interactiveTables];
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
@property(nonatomic) BOOL source, instant, untitled, recovered, automatic;
@property(nonatomic) JMDCheckpoint *checkpoint;
@property(nonatomic) NSTimer *cacheTimer, *saveTimer;
@property(nonatomic) NSString *cacheError, *saveError;
@property(nonatomic) NSUInteger generation;
@property(nonatomic) BOOL cached, checkpointing;
@property(nonatomic) NSTimeInterval firstEdit, lastEdit;
@end
@implementation JMDTab
- (instancetype)init {
    if ((self = [super init])) _state = jmd_create();
    return self;
}
- (void)dealloc {
    [_cacheTimer invalidate];
    [_saveTimer invalidate];
    jmd_destroy(_state);
}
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
    BOOL _installing, _reviewing, _groupReview;
    __weak JMDTab *_writingTab;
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

// Both editors use source offsets. The tab remembers its choice in preview.
- (BOOL)instant { return _showingSource && _tab.instant; }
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
        if (tab.untitled) continue;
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
    if (_text.cellEditor && ![_text finishCell:YES]) return;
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
    BOOL obsidian = [_defaults boolForKey:@"obsidian"];
    BOOL interactive = [_defaults boolForKey:@"interactiveTables"];
    [_loads addOperationWithBlock:^{
        @autoreleasepool {
            JMDDocument *doc = [JMDDocument new];
            doc.style = style;
            doc.obsidian = obsidian;
            doc.interactiveTables = interactive;
            JMDLoad *loaded = prepare(doc,url,nil);
            dispatch_async(dispatch_get_main_queue(), ^{
                JMDReader *reader = weakSelf;
                JMDTab *tab = weakTab;
                BOOL current = reader && tab && tab.ticket == ticket && tab.pending;
                BOOL composing = current && reader->_tab == tab && (reader.text.hasMarkedText || reader.text.cellEditor);
                BOOL replacing = current && tab == reader->_tab && !expected;
                if (current && (composing || (replacing && reader.window.attachedSheet) ||
                        (expected && (reader->_tab != tab || reader.home || doc.revision != expected)))) {
                    if (loaded) jmd_accept(NULL,ticket,loaded,0);
                    jmd_fail(tab.state,ticket);
                    [reader->_pending removeObjectIdenticalTo:tab];
                    tab.pending = nil;
                    [tab.document.watch recheck];
                    [reader finishResolution:NO];
                    return;
                }
                NSUInteger anchor = expected && current ? reader.topOffset : 0;
                if (loaded && replacing && !expected) [reader rememberPosition];
                // The Rust side consumes the result even after cancellation.
                if (loaded && !jmd_accept(current ? tab.state : NULL, ticket, loaded,
                        current && tab == reader->_tab ? reader.displayAnchor : 0)) return;
                if (!current) return;
                [reader->_pending removeObjectIdenticalTo:tab];
                tab.pending = nil;
                if (!loaded) {
                    if (jmd_fail(tab.state,ticket)) [reader showError:doc.error];
                    [reader refreshExtension];
                    return;
                }
                [reader forgetDraft:tab];
                tab.url = url;
                tab.key = tab.pendingKey;
                if (expected) doc.collapsed = tab.document.collapsed;
                [reader->_text breakUndoCoalescing];
                tab.editor = nil;
                tab.document = doc;
                tab.source = expected && reader.showingSource;
                tab.instant = expected && tab.instant;
                tab.anchor = expected ? MIN(anchor,tab.source ? [reader projectedSource:tab].length : doc.body.length)
                                      : [reader restoredAnchor:tab];
                tab.selection = NSMakeRange(tab.anchor,0);
                if (![reader->_tabs containsObject:tab]) [reader->_tabs addObject:tab];
                // Show the first usable window promptly. For a batch, avoid
                // laying out intermediate tabs, or stealing focus after the
                // user has selected a different document.
                if (expected || replacing || !reader->_active || (reader->_activatePending && !reader->_pending.count &&
                        !reader.text.hasMarkedText && !reader.text.cellEditor && !reader.window.attachedSheet)) {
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


// Untitled URLs are unique parsing anchors only. They never enter recents,
// Finder, the folder tree, or a save operation as an overwrite target.
static NSURL *draftURL(void) {
    static NSUInteger counter;
    NSString *name = ++counter == 1 ? @"未命名.md" : [NSString stringWithFormat:@"未命名 %lu.md",counter];
    NSURL *root = [NSFileManager.defaultManager.temporaryDirectory URLByAppendingPathComponent:NSUUID.UUID.UUIDString];
    return [root URLByAppendingPathComponent:name];
}

- (JMDReader *)draftWindow {
    if (_text.cellEditor && ![_text finishCell:YES]) return nil;
    if (_window.attachedSheet || _text.hasMarkedText || _saving || _reviewing) { NSBeep(); return nil; }
    if (!self.multiple && (_tab || _pending.count)) {
        if ([NSApp.delegate isKindOfClass:JMDApplication.class])
            return [(JMDApplication *)NSApp.delegate newReader];
        NSBeep();
        return nil;
    }
    return self;
}
- (void)newDocument:(id)sender {
    JMDReader *target = self.draftWindow;
    if (!target) return;
    JMDTab *tab = [JMDTab new];
    tab.url = draftURL();
    tab.source = tab.untitled = YES;
    tab.document = [JMDDocument new];
    if (!target->_style) target->_style = [[JMDStyle alloc] initWithDefaults:target.defaults];
    tab.document.style = target.style;
    tab.document.obsidian = [target.defaults boolForKey:@"obsidian"];
    tab.document.interactiveTables = [target.defaults boolForKey:@"interactiveTables"];
    JMDLoad *loaded = prepare(tab.document,tab.url,@"");
    if (!loaded || !jmd_accept(tab.state,jmd_begin(tab.state),loaded,0)) {
        [target showError:tab.document.error ?: @"无法新建文档。"];
        return;
    }
    target->_activatePending = NO;
    [target->_tabs addObject:tab];
    [target displayTab:tab];
}

- (void)scanRecovery:(NSNotification *)note {
    __weak JMDReader *weak = self;
    [JMDRecoveryEntry list:^(NSArray *entries, NSString *error) {
        JMDReader *reader = weak;
        if (!reader.window) return;
        reader->_recoveryCount = entries.count;
        reader->_welcome.recoveryCount = entries.count;
    }];
}
- (void)recoverDocuments:(id)sender {
    if (_window.attachedSheet || _saving || _reviewing || _text.hasMarkedText) return;
    if (!_window) [self showHome:nil];
    [JMDRecoveryEntry list:^(NSArray *entries, NSString *error) {
        if (!self.window || self.window.attachedSheet) return;
        self->_recoveryCount = self->_welcome.recoveryCount = entries.count;
        if (!entries.count) {
            NSAlert *alert = [NSAlert new];
            alert.messageText = error ?: @"没有待恢复的文档";
            [alert beginSheetModalForWindow:self.window completionHandler:nil];
            return;
        }
        [JMDRecoveryEntry choose:entries inWindow:self.window completion:^(JMDRecoveryEntry *entry, BOOL discard) {
            [entry claim:^(JMDCheckpoint *lease, NSString *failure) {
                if (!self.window || self.window.attachedSheet) return;
                if (!lease) {
                    [self scanRecovery:nil];
                    [self editingError:failure];
                    return;
                }
                if (discard) {
                    [lease clear:^(NSString *message) {
                        if (message && self.window) [self editingError:message];
                        [NSNotificationCenter.defaultCenter postNotificationName:@"JMDRecoveryChanged" object:nil];
                    }];
                } else [self restoreEntry:entry lease:lease];
            }];
        }];
    }];
}
- (BOOL)alreadyOpen:(NSURL *)url {
    NSArray *readers = [NSApp.delegate isKindOfClass:JMDApplication.class]
        ? [(JMDApplication *)NSApp.delegate readers] : @[self];
    NSURL *key = fileKey(url);
    for (JMDReader *reader in readers) {
        for (JMDTab *tab in reader->_tabs) if (!tab.untitled && [fileKey(tab.url) isEqual:key]) return YES;
        for (JMDTab *tab in reader->_pending) if ([fileKey(tab.pending) isEqual:key]) return YES;
    }
    return NO;
}
- (void)restoreEntry:(JMDRecoveryEntry *)entry lease:(JMDCheckpoint *)lease {
    // Decode and project in memory. Never replace an existing file owner.
    NSURL *url = entry.url ?: draftURL();
    JMDDocument *doc = [JMDDocument new];
    doc.style = _style;
    doc.revision = entry.revision;
    doc.bom = entry.bom;
    doc.obsidian = [_defaults boolForKey:@"obsidian"];
    doc.interactiveTables = [_defaults boolForKey:@"interactiveTables"];
    [_loads addOperationWithBlock:^{
        @autoreleasepool {
            if (entry.url) doc.watch = [[JMDFileWatch alloc] initWithURL:url];
            JMDLoad *loaded = prepare(doc,url,entry.edited);
            dispatch_async(dispatch_get_main_queue(), ^{
                JMDTab *tab = [JMDTab new];
                if (!loaded || !jmd_accept(tab.state,jmd_begin(tab.state),loaded,0)) {
                    if (self.window) [self showError:doc.error ?: @"无法恢复文档，副本已保留。"];
                    return;
                }
                if (!self.window) return;
                BOOL detached = entry.url && [self alreadyOpen:entry.url];
                JMDReader *target = self.draftWindow;
                if (!target) return;
                if (!target->_style) target->_style = doc.style;
                tab.url = detached ? draftURL() : url;
                tab.untitled = !entry.url || detached;
                if (detached) {
                    doc.watch = nil;
                    doc.revision = 0;
                }
                tab.document = doc;
                tab.editor = [[JMDSourceSession alloc] initWithOriginal:entry.original];
                tab.editor.text = entry.edited;
                [tab.editor changed:entry.edited];
                tab.editor.needsPreview = detached;
                tab.checkpoint = lease;
                tab.cached = tab.recovered = tab.source = YES;
                [target->_tabs addObject:tab];
                target->_activatePending = NO;
                [target displayTab:tab];
                [NSNotificationCenter.defaultCenter postNotificationName:@"JMDRecoveryChanged" object:nil];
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
    _text.onImage = ^(NSURL *url, NSData *bitmap) { [weak insertImage:url bitmap:bitmap]; };
    _text.onInstant = ^(NSRange selection) {
        JMDReader *reader = weak;
        if (!reader || reader.home || reader.showingSource || NSMaxRange(selection)>reader.text.string.length) return;
        reader->_tab.editor.hasSelectionPair = NO;
        reader.text.selectedRange = selection;
        [reader editInstant:nil];
    };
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
    [events addObserver:self selector:@selector(scanRecovery:) name:@"JMDRecoveryChanged" object:nil];
    [events addObserver:self selector:@selector(updateWelcome:) name:@"JMDRecentChanged" object:_defaults];
    [events addObserver:self selector:@selector(settingsChanged:) name:JMDPreferencesChanged object:_defaults];
    [self applyColors];
    [self layout];
}

- (void)showHome:(id)sender {
    if (_text.cellEditor && ![_text finishCell:YES]) return;
    if (_text.hasMarkedText || _window.attachedSheet || _saving || _reviewing) { NSBeep(); return; }
    [self presentHome];
}
- (void)presentHome {
    [self cancelLoads];
    if (!_window) {
        _style = [[JMDStyle alloc] initWithDefaults:_defaults];
        [self createWindow];
    }
    if (!_welcome) {
        _welcome = [JMDWelcome new];
        __weak JMDReader *weak = self;
        _welcome.onNew = ^{ [weak newDocument:nil]; };
        _welcome.onRecover = ^{ [weak recoverDocuments:nil]; };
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
    [self scanRecovery:nil];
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
- (void)showFontSize {
    if (!self.appearanceOpen) [self toggleAppearance:nil];
    [_panel focusFontSize];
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
    NSMutableIndexSet *untitled = [NSMutableIndexSet indexSet];
    for (NSUInteger i=0; i<_tabs.count; i++) if (_tabs[i].untitled) [untitled addIndex:i];
    [_header setUntitledTabs:untitled];
    [self updateSaveIndicator];
}
- (void)selectTab:(NSUInteger)index {
    if (_text.cellEditor && ![_text finishCell:YES]) return;
    if (index >= _tabs.count) return;
    _activatePending = NO;
    if (_window.miniaturized) [_window deminiaturize:nil];
    if (_text.hasMarkedText || _window.attachedSheet || _saving || _reviewing) { NSBeep(); return; }
    if (_tabs[index] != _tab || _home) [self displayTab:_tabs[index]];
    else [_window makeKeyAndOrderFront:nil];
}
- (void)closeTab:(NSUInteger)index {
    if (_text.cellEditor && ![_text finishCell:YES]) return;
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
    if (active) [self rememberPosition];
    [self forgetDraft:tab];
    [_tabs removeObjectAtIndex:index];
    if (!active) { [self refreshTabs]; return; }
    // The closing sheet can still be attached during its completion.
    // This approved transition must not go through selectTab's user guards.
    _activatePending = NO;
    if (_tabs.count) { [self displayTab:_tabs[MIN(index,_tabs.count-1)]]; return; }
    [self endReadingTools];
    _active = nil;
    _tab = nil;
    _showingSource = NO;
    _text.instantLayout = nil;
    _text.markup = nil;
    _text.editable = NO;
    _text.string = @"";
    [_outline setTitles:@[] levels:@[]];
    [self presentHome];
}
- (void)rememberTab {
    if (!_tab || _home) return;
    [self rememberPosition];
    if (_showingSource) {
        [_text breakUndoCoalescing];
        _tab.editor.text = _text.string;
    }
    _tab.anchor = self.topOffset;
    _tab.selection = _text.selectedRange;
    _tab.source = _showingSource;
}

// Save only the UTF-16 source anchor and view choice, with separate path
// and byte fingerprints. No bookmark, extra pathname or text in preferences.
static NSString *positionId(NSURL *url) {
    uint64_t key = jmd_position_key(url.URLByStandardizingPath.fileSystemRepresentation);
    return key ? [@(key) stringValue] : nil;
}
- (void)clearPositions { [_defaults removeObjectForKey:JMDReadingPositions]; }
- (void)rememberPosition {
    if (!_tab || _home || ![_tabs containsObject:_tab] || _tab.untitled || _tab.recovered ||
        !_active.revision || _tab.editor.dirty || _text.hasMarkedText || _text.cellEditor) return;
    NSString *key = positionId(_tab.url);
    if (!key) return;
    NSUInteger top = self.topOffset;
    NSUInteger source = top && !_showingSource ? jmd_map(_tab.state,top,true,false) : top;
    NSDictionary *latest = @{@"id":key, @"revision":[@(_active.revision) stringValue],
                             @"source":@(source), @"instant":@(_tab.instant)};
    NSArray *saved = [_defaults arrayForKey:JMDReadingPositions];
    NSMutableArray *slots = [NSMutableArray arrayWithObject:latest];
    for (NSDictionary *item in saved) {
        if ([item isKindOfClass:NSDictionary.class] && ![item[@"id"] isEqual:key]) [slots addObject:item];
        if (slots.count==32) break;
    }
    if (![slots isEqualToArray:saved]) [_defaults setObject:slots forKey:JMDReadingPositions];
}
- (NSUInteger)restoredAnchor:(JMDTab *)tab {
    NSString *key = positionId(tab.url);
    for (NSDictionary *item in [_defaults arrayForKey:JMDReadingPositions]) {
        if (![item isKindOfClass:NSDictionary.class] || ![item[@"id"] isEqual:key]) continue;
        tab.instant = [item[@"instant"] isEqual:@YES];
        if (![item[@"revision"] isEqual:[@(tab.document.revision) stringValue]] ||
            ![item[@"source"] isKindOfClass:NSNumber.class]) return 0;
        NSUInteger source = [item[@"source"] unsignedIntegerValue];
        if (!source || source>16*1024*1024) return 0;
        NSUInteger offset = jmd_map(tab.state,source,false,false);
        return offset <= tab.document.body.length ? offset : 0;
    }
    return jmd_resume(tab.state);
}
- (void)displayTab:(JMDTab *)tab {
    if (!_window) {
        [self createWindow];
        [self scanRecovery:nil];
    }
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
    _window.representedURL = tab.untitled ? nil : url;
    _header.filename.stringValue = url.lastPathComponent;
    _header.filename.toolTip = tab.untitled ? @"选择「保存」指定文件位置" : url.path;
    _workspace.currentURL = _window.representedURL;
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
    if (!tab.untitled && !tab.recovered) [self rememberRecent:url];
    doc.watch.onChange = ^{ [weak diskChanged]; };
    [doc.watch start:doc.revision];
    if (tab.recovered) [doc.watch recheck];
    if (![self usesCurrentExtensions:doc]) [self refreshExtension];
    else if (tab.editor.needsPreview) [self scheduleProjection];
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
    if ([key isEqual:@"obsidian"] || [key isEqual:@"interactiveTables"]) {
        [_text clearTableHover];
        [self refreshExtension];
        return;
    }
    if ([key isEqual:@"autoSaveMode"]) {
        for (JMDTab *tab in _tabs) [self scheduleAutosave:tab];
        [self updateSaveIndicator];
        return;
    }
    if ([key isEqual:@"multiTab"]) {
        [self cancelLoads];
        if (!self.multiple) {
            for (JMDTab *tab in _tabs) if (tab != _tab) [self forgetDraft:tab];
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
            if (_showingSource) [self styleEditor];
            else [_text.textStorage setAttributedString:_active.body];
            if (!_text.hasMarkedText) _text.selectedRange = selection;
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
    _header.instant = self.instant;
    [_header updateStyle:_style source:_showingSource focused:_focused tree:!_workspace.hidden];
    [self updateSaveIndicator];
    [_status setCount:_characters style:_style];
    [_status configure:_active.fields ?: @[] atTop:[_defaults boolForKey:@"propertiesAtTop"] source:_showingSource];
    _status.detail = [NSString stringWithFormat:@"约 %lu 分钟\n%@\n正文宽度  %ld px\n.%@ · %@",_minutes,
        self.instant ? @"即时编辑" : _showingSource ? @"源码编辑" : @"预览模式", (long)_pageWidth, _tab.url.pathExtension ?: @"md", _format ?: @""];
}

- (void)updateInset:(NSNotification *)note {
    if (!_pageWidth) return;
    CGFloat inset = MAX(12, (NSWidth(_scroll.contentView.bounds)-_pageWidth)/2);
    BOOL show = !_home && (!_showingSource || self.instant) && _active.fields.count && [_defaults boolForKey:@"propertiesAtTop"];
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
        __weak JMDReader *owner = self;
        if (self.instant) _properties.onEdit = ^(NSButton *sender) { [owner propertyMenu:sender]; };
        else _properties.onEdit = nil;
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
    NSInteger toolbar = _focused ? ([_defaults boolForKey:@"focusToolbar"] ? JMDToolbarFloat : JMDToolbarHidden) :
        [_defaults integerForKey:@"toolbarMode"];
    BOOL editing = _showingSource && !_home && !(narrow && (_treeVisible && !_focused));
    BOOL pinned = editing && toolbar == JMDToolbarTop;
    BOOL floating = editing && toolbar == JMDToolbarFloat;
    if ((pinned || floating) && !_formatBar) {
        _formatBar = [JMDFormatBar new];
        _formatBar.reader = self;
        [_canvas addSubview:_formatBar positioned:NSWindowBelow relativeTo:_header];
    }
    _formatBar.hidden = !(pinned || floating);
    if (pinned) available -= 34;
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
    CGFloat bottom = base+(floating ? 50 : (dock && !_status.hidden ? 44 : 0));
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
    CGFloat railBase = base + (floating ? 38 : 0);
    _outline.frame = NSMakeRect(width-262,railBase+16,240,available-32-railBase);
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
    if (pinned || floating) {
        CGFloat first = _workspace.hidden ? 0 : treeWidth;
        if (panel && !narrow) first = NSMaxX(_panel.frame)+8;
        if (pinned) {
            _formatBar.frame = NSMakeRect(first,available,width-first,34);
        } else {
            first = MAX(first+8, _status.hidden ? 8 : NSMaxX(_status.frame)+8);
            CGFloat w = MIN(536,MIN(_pageWidth,width-first-8));
            CGFloat x = MAX(first,MIN(width-w-8,floor(_pageLeft+(_pageWidth-w)/2)));
            _formatBar.frame = NSMakeRect(x,base+8,w,34);
        }
        [_formatBar updateStyle:_style pinned:pinned];
    }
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
    [_text cancelContinuation];
    if (_text.cellEditor) {
        if ([_text finishCell:NO]) [_window makeFirstResponder:_text];
        return YES;
    }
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
        } else {
            if (result == NSAlertThirdButtonReturn) {
                // Another sheet can still cancel the batch. Keep a recovery
                // copy, but never write declined edits to the original.
                tab.saveError = @"上次关闭时已选择不保存，请手动保存以恢复自动写入。";
                [self updateSaveIndicator];
            }
            next(result == NSAlertThirdButtonReturn);
        }
    }];
}
+ (void)reviewReaders:(NSArray<JMDReader *> *)readers keepingCurrent:(BOOL)keep completion:(void (^)(BOOL))done {
    // Other windows remain interactive while a sheet is open. An edit
    // there invalidates earlier discard approvals, including on Cmd+Q.
    NSMutableArray *validate = [NSMutableArray array];
    for (JMDReader *reader in readers) {
        if (reader.text.cellEditor && ![reader.text finishCell:YES]) { done(NO); return; }
        NSUInteger serial = reader->_edits;
        JMDTab *retained = reader->_tab;
        NSArray *tabs = reader->_tabs.copy;
        [validate addObject:[^BOOL{
            return !reader.saving && !reader.text.hasMarkedText && !reader.text.cellEditor && !reader->_reviewing &&
                reader->_edits == serial && [reader->_tabs isEqualToArray:tabs] &&
                (!keep || retained == reader->_tab);
        } copy]];
    }
    // A discard in one window is provisional while a different window
    // shows its sheet. Never autosave those edits between the two answers.
    for (JMDReader *reader in readers) if (reader->_groupReview) { done(NO); return; }
    for (JMDReader *reader in readers) reader->_groupReview = YES;
    [self reviewWindow:0 readers:readers keep:keep completion:^(BOOL ok) {
        for (BOOL (^valid)(void) in validate) if (!valid()) ok = NO;
        for (JMDReader *reader in readers) {
            reader->_groupReview = NO;
            for (JMDTab *tab in reader->_tabs) [reader scheduleAutosave:tab];
        }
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
    if (_text.cellEditor && ![_text finishCell:YES]) return NO;
    if (_saving || _reviewing || _text.hasMarkedText || sender.attachedSheet) { NSBeep(); return NO; }
    if (!self.hasChanges) return YES;
    [self reviewTabs:_tabs.copy completion:^(BOOL ok) {
        if (ok) [sender close];
    }];
    return NO;
}

- (void)windowWillClose:(NSNotification *)note {
    [self rememberPosition];
    [NSNotificationCenter.defaultCenter removeObserver:self];
    if (!_window.zoomed && !(_window.styleMask & NSWindowStyleMaskFullScreen)) [_window saveFrameUsingName:@"NativeReader"];
    [self cancelLoads];
    [self endReadingTools];
    _notice = nil;
    _properties = nil;
    _findBar = nil;
    [self clearApprovedDrafts];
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
    result->value = JMDString(value.data,value.length);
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
        case 4: {
            if (result.heading > view.string.length) { [self showError:@"没有找到文档内的位置。"]; break; }
            view.selectedRange = NSMakeRange(result.heading,0);
            [self scrollTo:result.heading];
            [_window makeFirstResponder:view];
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
- (void)styleEditor {
    [_text clearTableHover];
    if (_text.hasMarkedText) {
        // Preferences can change in a different window while an IME owns
        // this view. Restyle once it gives the buffer back, even on cancel.
        __weak JMDReader *weak = self;
        __weak JMDTab *tab = _tab;
        JMDStyle *requested = _style;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW,120*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
            JMDReader *owner = weak;
            if (owner && owner->_tab == tab && owner.style == requested && owner.showingSource && !owner.home)
                [owner styleEditor];
        });
        return;
    }
    [_text cancelContinuation];
    if (self.instant) {
        _text.instantLayout = [[JMDInstantLayout alloc] initWithView:_text style:_style];
        [_text.instantLayout refresh];
    } else {
        _text.instantLayout = nil;
        [_text.textStorage setAttributes:_style.sourceAttributes range:NSMakeRange(0,_text.string.length)];
        _text.typingAttributes = _style.sourceAttributes;
    }
}
- (void)installText {
    _installing = YES;
    [_text clearTableHover];
    [_text cancelContinuation];
    _text.instantLayout = nil;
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
        if (self.instant) [self styleEditor];
        else _text.typingAttributes = _style.sourceAttributes;
    } else {
        [_text.textStorage setAttributedString:_active.body];
        _text.markup = _active.markup;
    }
    _installing = NO;
}

- (void)textViewDidChangeSelection:(NSNotification *)note {
    if (_installing || note.object != _text) return;
    if (!NSEqualRanges(_text.selectedRange,NSMakeRange(_text.string.length,0))) [_text cancelContinuation];
    if (!_showingSource && !NSEqualRanges(_text.selectedRange,_tab.editor.previewSelection))
        _tab.editor.hasSelectionPair = NO;
    [_text.instantLayout selectionChanged];
    [_formatBar refreshSelection];
}

- (NSInteger)autosaveMode {
    NSInteger mode = [_defaults integerForKey:@"autoSaveMode"];
    return mode >= 1 && mode <= 3 ? mode : 0;
}
- (NSString *)liveText:(JMDTab *)tab {
    return _tab == tab && _showingSource && !_home ? _text.string.copy : tab.editor.text;
}

- (void)clearCheckpoint:(JMDTab *)tab {
    [tab.cacheTimer invalidate];
    tab.cacheTimer = nil;
    tab.cached = NO;
    tab.cacheError = nil;
    JMDCheckpoint *lease = tab.checkpoint;
    if (!lease) return;
    NSUInteger generation = ++tab.generation;
    __weak JMDReader *weak = self;
    __weak JMDTab *weakTab = tab;
    [lease clear:^(NSString *error) {
        JMDTab *owner = weakTab;
        if (owner && owner.generation == generation) {
            owner.cacheError = error;
            if (!error && owner.checkpoint == lease) owner.checkpoint = nil;
            [weak updateSaveIndicator];
        }
        if (error) NSLog(@"JustMD: %@",error);
    }];
}
- (void)forgetDraft:(JMDTab *)tab {
    [tab.saveTimer invalidate];
    tab.saveTimer = nil;
    tab.firstEdit = tab.lastEdit = 0;
    tab.untitled = tab.automatic = tab.recovered = NO;
    tab.saveError = nil;
    [self clearCheckpoint:tab];
    tab.checkpoint = nil;
}
- (void)clearApprovedDrafts {
    for (JMDTab *tab in _tabs) [self forgetDraft:tab];
}

// A bounded cadence also checkpoints continuous typing. A separate timer
// below implements the user-selected policy for writing the actual file.
- (void)scheduleCheckpoint:(JMDTab *)tab {
    if (tab.cacheTimer || tab.checkpointing || !tab.editor.dirty) return;
    __weak JMDReader *weak = self;
    __weak JMDTab *weakTab = tab;
    tab.cacheTimer = [NSTimer scheduledTimerWithTimeInterval:0.20 repeats:NO block:^(NSTimer *timer) {
        JMDReader *reader = weak;
        JMDTab *owner = weakTab;
        if (!reader || !owner || timer != owner.cacheTimer) return;
        owner.cacheTimer = nil;
        if (reader->_tab == owner && reader.text.hasMarkedText) {
            [reader scheduleCheckpoint:owner];
            return;
        }
        if (!owner.editor.dirty) return;
        if (!owner.checkpoint) owner.checkpoint = [JMDCheckpoint new];
        NSUInteger generation = owner.generation;
        owner.checkpointing = YES;
        [owner.checkpoint writeURL:owner.untitled ? nil : owner.url
            original:owner.untitled ? @"" : owner.editor.baseline text:[reader liveText:owner]
            bom:owner.document.bom revision:owner.document.revision completion:^(NSString *error) {
                JMDTab *current = weakTab;
                if (!current) return;
                current.checkpointing = NO;
                if (generation != current.generation) {
                    // Coalesce edits during slow I/O instead of queueing
                    // a full copy of the document on every timer tick.
                    if (current.checkpoint) [weak scheduleCheckpoint:current];
                    return;
                }
                current.cached = !error;
                current.cacheError = error;
                [weak updateSaveIndicator];
            }];
    }];
}
- (BOOL)canAutosave:(JMDTab *)tab {
    return self.autosaveMode && tab.editor.dirty && !tab.untitled && !tab.recovered && !tab.saveError &&
        tab.document.watch && tab.document.watch.revision == tab.document.revision;
}
- (void)scheduleAutosave:(JMDTab *)tab {
    [tab.saveTimer invalidate];
    tab.saveTimer = nil;
    if (_groupReview || ![self canAutosave:tab]) return;
    NSTimeInterval now = NSProcessInfo.processInfo.systemUptime;
    uint64_t delay = jmd_autosave_delay(self.autosaveMode,(now-tab.firstEdit)*1000,(now-tab.lastEdit)*1000);
    if (delay == UINT64_MAX) return;
    __weak JMDReader *weak = self;
    __weak JMDTab *weakTab = tab;
    tab.saveTimer = [NSTimer scheduledTimerWithTimeInterval:MAX(0.05,delay/1000.0) repeats:NO block:^(NSTimer *timer) {
        JMDReader *reader = weak;
        JMDTab *owner = weakTab;
        if (!reader || !owner || timer != owner.saveTimer) return;
        owner.saveTimer = nil;
        if (reader->_groupReview || ![reader canAutosave:owner]) return;
        if (reader.saving || reader->_reviewing || reader.window.attachedSheet || reader->_pending.count ||
                (reader->_tab == owner && reader.text.hasMarkedText)) {
            [reader scheduleAutosave:owner];
            return;
        }
        [reader writeTab:owner copy:nil expected:owner.document.revision automatic:YES];
    }];
}
- (void)trackChanges:(JMDTab *)tab {
    BOOL timed = tab.firstEdit && tab.saveTimer && self.autosaveMode >= 2;
    tab.generation++;
    tab.automatic = tab.cached = NO;
    if (tab.editor.dirty) {
        tab.lastEdit = NSProcessInfo.processInfo.systemUptime;
        if (!tab.firstEdit) tab.firstEdit = tab.lastEdit;
        [self scheduleCheckpoint:tab];
    } else {
        tab.firstEdit = tab.lastEdit = 0;
        tab.saveError = nil;
        // Undo during a write can make the old baseline dirty again as
        // soon as that snapshot commits. Let the completion decide.
        if (_writingTab != tab) [self clearCheckpoint:tab];
    }
    if (!timed || !tab.editor.dirty) [self scheduleAutosave:tab];
}
- (void)diskChanged {
    [self scheduleAutosave:_tab];
    [self updateSaveIndicator];
    [self updateNotice];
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
    BOOL writing = _saving && _tab == _writingTab;
    [_header setDirtyTabs:dirty saving:writing dirty:self.dirty];
    NSString *label = nil, *hint = nil;
    if (!writing) {
        if (_tab.cacheError) {
            label = @"缓存失败";
            hint = _tab.cacheError;
        } else if (_tab.recovered) {
            label = @"恢复副本";
            hint = @"请核对并手动保存，恢复的内容不会自动写入原文件。";
        } else if (_tab.untitled) {
            label = _tab.cached ? @"已缓存" : self.dirty ? @"未保存" : @"未命名";
            hint = @"按 ⌘S 选择保存位置。草稿仅保存在本机恢复目录中。";
        } else if (self.dirty && self.autosaveMode && ![self canAutosave:_tab]) {
            label = @"自动保存已暂停";
            hint = _tab.saveError ?: @"源文件已变化，请先核对后手动保存。";
        } else if (self.dirty && self.autosaveMode) {
            label = @"等待保存";
            hint = @[@"",@"停笔后自动保存",@"首次修改后 3 分钟保存",@"首次修改后 5 分钟保存"][self.autosaveMode];
        } else if (_tab.automatic) {
            label = @"已自动保存";
        } else if (_tab.cached) {
            hint = @"恢复副本已缓存，按 ⌘S 保存到原文件。";
        }
    }
    [_header setSaveLabel:label hint:hint];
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
    [_text clearTableHover];
    [_tab.editor changed:_text.string];
    // NSTextView restores attributed text during undo, possibly from a
    // different editor or theme. Retain the characters and current style.
    if (_tab.editor.undo.isUndoing || _tab.editor.undo.isRedoing) [self styleEditor];
    else [_text.instantLayout textChanged];
    [_formatBar refreshSelection];
    [self trackChanges:_tab];
    [self updateSaveIndicator];
    [self updateNotice];
    if (!_text.hasMarkedText) [_findBar refresh];
    [self scheduleProjection];
}
- (BOOL)usesCurrentExtensions:(JMDDocument *)doc {
    return doc.obsidian == [_defaults boolForKey:@"obsidian"] &&
           doc.interactiveTables == [_defaults boolForKey:@"interactiveTables"];
}
- (void)refreshExtension {
    if (!_active || _home || [self usesCurrentExtensions:_active]) return;
    // Do not reinstall an active source view or interrupt an IME. The
    // preview request will use the same buffer, BOM and baseline revision.
    if (_showingSource) {
        _tab.editor.needsPreview = YES;
        [self scheduleProjection];
    } else [self projectSource:NO];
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
    [self projectSource:switchToPreview then:nil];
}
- (void)projectSource:(BOOL)switchToPreview then:(dispatch_block_t)completion {
    if (_tab.pending || _home || _text.hasMarkedText) return;
    NSUInteger request = ++_projection;
    NSString *snapshot = self.sourceText;
    NSURL *url = _tab.url;
    JMDDocument *doc = [JMDDocument new];
    doc.style = _style;
    doc.bom = _active.bom;
    doc.revision = _active.revision;
    doc.obsidian = [_defaults boolForKey:@"obsidian"];
    doc.interactiveTables = [_defaults boolForKey:@"interactiveTables"];
    __weak JMDReader *weak = self;
    [_loads addOperationWithBlock:^{
        @autoreleasepool {
            JMDLoad *loaded = prepare(doc,url,snapshot);
            dispatch_async(dispatch_get_main_queue(), ^{
                JMDReader *owner = weak;
                if (!owner || request != owner->_projection || owner->_tab.pending || owner.text.hasMarkedText ||
                    ![owner usesCurrentExtensions:doc]) {
                    if (loaded) jmd_accept(NULL,0,loaded,0);
                    if (owner && request == owner->_projection && owner.text.hasMarkedText)
                        [owner scheduleProjection];
                    return;
                }
                if (!loaded) {
                    if (switchToPreview) [owner editingError:doc.error];
                    return;
                }
                JMDTab *tab = owner->_tab;
                NSUInteger top = 0, from = 0, until = 0;
                if (!owner.showingSource) {
                    // Display lengths can change when aliases and ==markers==
                    // appear. Map the live viewport through the previous source
                    // before the new projection consumes the old reader.
                    NSRange selected = owner.text.selectedRange;
                    NSUInteger visible = owner.topOffset;
                    top = visible ? jmd_map(tab.state,visible,true,false) : 0;
                    from = jmd_map(tab.state,selected.location,true,false);
                    until = selected.length ? jmd_map(tab.state,NSMaxRange(selected),true,true) : from;
                }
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
                if (owner.instant) [owner updateInset:nil];
                if (!owner.showingSource) {
                    if (doc.style != owner.style) [owner restyle];
                    else [doc.markup styleBody:doc.body style:owner.style width:owner->_pageWidth];
                    doc.prepared = YES;
                    NSUInteger start = jmd_map(tab.state,from,false,false);
                    NSUInteger end = until>from ? jmd_map(tab.state,until,false,true) : start;
                    tab.anchor = top ? jmd_map(tab.state,top,false,false) : 0;
                    tab.selection = NSMakeRange(start,MAX(start,end)-start);
                    tab.editor.hasSelectionPair = NO;
                    [owner installText];
                    [owner layout];
                    owner.text.selectedRange = tab.selection;
                    [owner.findBar refresh];
                    [owner scrollTo:tab.anchor];
                } else if (switchToPreview) [owner toggleSource:nil];
                [owner scrolled:nil];
                if (completion) completion();
            });
        }
    }];
}
- (void)viewTable:(NSUInteger)number {
    if (!self.instant || !self.canFormat || _tab.pending) return;
    NSRange selection = _text.selectedRange;
    JMDTab *tab = _tab;
    NSUInteger edits = _edits;
    __weak JMDReader *weak = self;
    BOOL (^current)(void) = ^BOOL{
        JMDReader *owner = weak;
        return owner && owner->_tab == tab && owner->_edits == edits && owner.instant &&
               !tab.pending && NSEqualRanges(owner.text.selectedRange,selection);
    };
    if (tab.editor.needsPreview || ![self usesCurrentExtensions:_active]) {
        [self projectSource:NO then:^{
            if (current()) [weak viewTable:number];
        }];
        return;
    }
    if (number >= _active.markup.tables.count) { NSBeep(); return; }
    if (!_active.prepared) {
        [_active.markup styleBody:_active.body style:_style width:_pageWidth];
        _active.prepared = YES;
    }
    JMDTable *table = _active.markup.tables[number];
    JMDTableViewer *viewer = [_active.markup viewerForTable:table text:_active.body.string];
    if (!viewer) { NSBeep(); return; }
    JMDMarkup *markup = _active.markup;
    viewer.openLinkAt = ^(NSUInteger at) {
        if (current()) JMDOpenTableAddress([markup linkAt:at]);
    };
    viewer.jumpToCell = ^(NSUInteger row, NSUInteger column) {
        if (!current() || !weak.canFormat) return;
        [weak.window makeFirstResponder:weak.text];
        NSString *position = [NSString stringWithFormat:@"%lu,%lu",row,column];
        if (![weak.text runTable:JMDJumpToCell argument:position]) NSBeep();
    };
    [viewer showInWindow:_window];
}
- (void)copySource:(id)sender {
    if (!_active || _home) return;
    [NSPasteboard.generalPasteboard clearContents];
    [NSPasteboard.generalPasteboard setString:self.sourceText forType:NSPasteboardTypeString];
}

- (void)toggleSource:(id)sender {
    if (_showingSource) [self previewDocument:sender];
    else [self enterEditor:_tab.instant];
}
- (void)toggleEditor:(id)sender { [self enterEditor:!_tab.instant]; }
- (void)editInstant:(id)sender { [self enterEditor:YES]; }
- (void)editSource:(id)sender { [self enterEditor:NO]; }
- (BOOL)canChangeMode {
    if (_text.cellEditor && ![_text finishCell:YES]) return NO;
    return _active && !_home && !_text.hasMarkedText && !_window.attachedSheet && !_tab.pending;
}
- (void)previewDocument:(id)sender {
    if (!_showingSource || !self.canChangeMode) return;
    if (_tab.editor.needsPreview) { [self projectSource:YES]; return; }
    [self switchEditing:NO];
}
- (void)enterEditor:(BOOL)instant {
    if (!self.canChangeMode) return;
    if (!_showingSource) {
        _tab.instant = instant;
        [self switchEditing:YES];
        return;
    }
    // An explicit choice supersedes an outstanding switch to preview.
    if (_tab.editor.needsPreview) [self scheduleProjection];
    if (self.instant == instant) { [_window makeFirstResponder:_text]; return; }
    [_text breakUndoCoalescing];
    NSRange selection = _text.selectedRange;
    NSUInteger top = self.topOffset;
    _tab.instant = instant;
    [self styleEditor];
    _text.selectedRange = selection;
    [self updateControls];
    [self updateInset:nil];
    [self scrollTo:top];
    [_window makeFirstResponder:_text];
}
- (void)switchEditing:(BOOL)source {
    [_text breakUndoCoalescing];
    NSRange selection = _text.selectedRange;
    NSUInteger top = self.topOffset;
    NSUInteger anchor = top ? jmd_map(_tab.state, top, source, false) : 0;
    NSUInteger start = jmd_map(_tab.state, selection.location, source, false);
    NSUInteger end = selection.length ? jmd_map(_tab.state, NSMaxRange(selection), source, true) : start;
    JMDSourceSession *editor = _tab.editor;
    if (source && editor.hasSelectionPair && NSEqualRanges(editor.previewSelection,selection)) {
        // Positions within hidden syntax have no distinct preview offset.
        // Restore them exactly on a round trip with no selection change.
        start = editor.editorSelection.location;
        end = NSMaxRange(editor.editorSelection);
    }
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
    if (!source) {
        editor.editorSelection = selection;
        editor.previewSelection = _text.selectedRange;
        editor.hasSelectionPair = YES;
    }
    [_text.instantLayout selectionChanged];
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
    [self editSource:nil];
    _text.selectedRange = NSMakeRange(0,0);
    [self scrollTo:0];
    [_window makeFirstResponder:_text];
}
- (void)propertyMenu:(NSButton *)sender {
    if (!self.instant || !self.canFormat) return;
    if (_tab.editor.needsPreview) { [self projectSource:NO]; NSBeep(); return; }
    NSMenu *menu = [NSMenu new];
    for (NSDictionary *field in _active.fields) {
        if ([field[@"kind"] integerValue] > 1) continue;
        NSMenuItem *item = [menu addItemWithTitle:field[@"key"] action:@selector(changeProperty:) keyEquivalent:@""];
        item.target = self;
        item.representedObject = field;
    }
    if (menu.numberOfItems) [menu addItem:NSMenuItem.separatorItem];
    [menu addItemWithTitle:@"查看源码" action:@selector(propertySource:) keyEquivalent:@""].target = self;
    [menu popUpMenuPositioningItem:nil atLocation:NSMakePoint(0,-4) inView:sender];
}
- (void)propertySource:(id)sender { [self showPropertiesSource]; }
- (void)changeProperty:(NSMenuItem *)item {
    if (!self.canFormat || !self.instant || _tab.editor.needsPreview) return;
    NSDictionary *field = item.representedObject;
    NSString *key = field[@"key"];
    BOOL tags = [field[@"kind"] integerValue] == 1;
    NSAlert *dialog = [NSAlert new];
    dialog.messageText = [@"编辑属性 · " stringByAppendingString:key];
    dialog.informativeText = tags ? @"每行一个标签。" : @"修改当前字段并保留原有注释。";
    [dialog addButtonWithTitle:@"应用"];
    [dialog addButtonWithTitle:@"取消"].keyEquivalent = @"\e";
    NSScrollView *box = [NSTextView scrollableTextView];
    box.frame = NSMakeRect(0,0,320,tags ? 110 : 54);
    NSTextView *text = box.documentView;
    text.richText = NO;
    text.automaticQuoteSubstitutionEnabled = NO;
    text.automaticDashSubstitutionEnabled = NO;
    text.font = [NSFont systemFontOfSize:14];
    text.string = field[@"value"];
    dialog.accessoryView = box;
    dialog.window.initialFirstResponder = text;
    JMDTab *tab = _tab;
    NSUInteger version = _edits;
    [dialog beginSheetModalForWindow:_window completionHandler:^(NSModalResponse result) {
        if (result != NSAlertFirstButtonReturn || text.hasMarkedText || self->_tab != tab ||
            self->_edits != version || [text.string isEqual:field[@"value"]]) return;
        [self.window makeFirstResponder:self.text];
        if (![self.text editProperty:key value:text.string])
            [self editingError:@"无法安全修改此字段，请检查内容或在源码模式编辑。"];
    }];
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
    if (_formatBar && !_formatBar.hidden && !_focused && [_defaults integerForKey:@"toolbarMode"] == JMDToolbarTop)
        y -= 34;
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
    BOOL floating = _formatBar && !_formatBar.hidden && NSMinY(_formatBar.frame)<48;
    CGFloat limit = floating ? NSMinX(_formatBar.frame)-8 : width-12;
    BOOL stack = x + NSWidth(_notice.frame) > limit;
    [_notice setFrameOrigin:NSMakePoint(stack ? NSMinX(_status.frame) : x,stack ? 50 : 12)];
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
    if (_text.cellEditor && ![_text finishCell:YES]) return;
    if (_reviewing || _saving || _home || !_active || _window.attachedSheet) return;
    [self writeToCopy:nil expected:_active.revision];
}
- (void)saveDocumentAs:(id)sender {
    if (_text.cellEditor && ![_text finishCell:YES]) return;
    if (_reviewing || _saving || _home || !_active || _text.hasMarkedText || _window.attachedSheet) return;
    [self chooseCopy];
}

// Reuse first save, including create-only semantics and cancellation. The
// selection and document may change while a save or image decode is pending.
- (void)insertImage:(NSURL *)url bitmap:(NSData *)bitmap {
    if (!self.canFormat || !_active || _saving || _reviewing || _pending.count || _resolution) {
        NSBeep();
        return;
    }
    NSRange selection = _text.selectedRange;
    if ((url && !url.isFileURL) || (!url && !bitmap.length) ||
        [_text.string rangeOfCharacterFromSet:NSCharacterSet.newlineCharacterSet options:0 range:selection].location!=NSNotFound) {
        [self editingError:@"请在同一段内选择图片的替代文字，或将光标置于插入位置。"];
        return;
    }
    __weak JMDReader *weak = self;
    __weak JMDTab *tab = _tab;
    NSUInteger serial = _edits;
    BOOL (^current)(void) = ^BOOL {
        JMDReader *owner = weak;
        return owner && owner->_tab == tab && owner->_edits == serial && owner.canFormat &&
            !owner->_pending.count && !owner->_reviewing && owner.window.representedURL &&
            NSEqualRanges(owner.text.selectedRange,selection);
    };
    void (^insert)(BOOL) = ^(BOOL saved) {
        if (saved && current()) [weak insertSavedImage:url bitmap:bitmap current:current];
    };
    if (_tab.untitled) {
        _resolution = insert;
        [self chooseCopy];
    } else insert(YES);
}

// Save an independent PDF, never print to the configured physical printer.
// The staging directory and print view belong only to this export. Publish
// by moving the completed PDF to a new file, without replacing an existing one.
static NSString *writePDF(JMDDocument *document, NSURL *target) {
    NSFileManager *files = NSFileManager.defaultManager;
    NSError *error = nil;
    NSURL *directory = [files URLForDirectory:NSItemReplacementDirectory inDomain:NSUserDomainMask
                            appropriateForURL:target create:YES error:&error];
    if (!directory) return error.localizedDescription ?: @"无法准备 PDF 临时目录。";
    NSURL *staged = [directory URLByAppendingPathComponent:@"JustMD.pdf"];
    @try {
        NSPrintInfo *info = NSPrintInfo.sharedPrintInfo.copy;
        info.jobDisposition = NSPrintSaveJob;
        info.dictionary[NSPrintJobSavingURL] = staged;
        info.dictionary[NSPrintAllPages] = @YES;
        info.paperSize = NSMakeSize(595.28,841.89);
        info.leftMargin = info.rightMargin = 42;
        info.topMargin = info.bottomMargin = 42;
        info.horizontalPagination = NSPrintingPaginationModeFit;
        info.verticalPagination = NSPrintingPaginationModeAutomatic;
        info.verticallyCentered = NO;
        CGFloat width = floor(info.paperSize.width-info.leftMargin-info.rightMargin);
        [document.markup styleBody:document.body style:document.style width:width];
        JMDTextView *view = [[JMDTextView alloc] initWithFrame:NSMakeRect(0,0,width,1)];
        view.drawsBackground = view.editable = view.selectable = NO;
        view.textContainerInset = NSZeroSize;
        view.textContainer.lineFragmentPadding = 0;
        view.textContainer.containerSize = NSMakeSize(width,CGFLOAT_MAX);
        view.layoutManager.delegate = view;
        view.markup = document.markup;
        [view.textStorage setAttributedString:document.body];
        [view.layoutManager ensureLayoutForTextContainer:view.textContainer];
        CGFloat h = ceil(NSMaxY([view.layoutManager usedRectForTextContainer:view.textContainer]));
        [view setFrameSize:NSMakeSize(width,MAX(1,h))];
        NSPrintOperation *job = [NSPrintOperation printOperationWithView:view printInfo:info];
        job.showsPrintPanel = job.showsProgressPanel = NO;
        if (![job.printInfo.jobDisposition isEqual:NSPrintSaveJob] ||
            ![job.printInfo.dictionary[NSPrintJobSavingURL] isEqual:staged] || ![job runOperation])
            return @"PDF 排版或写入失败。";
        CGPDFDocumentRef pdf = CGPDFDocumentCreateWithURL((__bridge CFURLRef)staged);
        BOOL valid = pdf && CGPDFDocumentGetNumberOfPages(pdf)>0;
        if (pdf) CGPDFDocumentRelease(pdf);
        if (!valid) return @"生成的 PDF 不可读。";
        if (![files moveItemAtURL:staged toURL:target error:&error])
            return error.localizedDescription ?: @"无法保存 PDF。";
    } @catch (NSException *exception) {
        return exception.reason ?: @"PDF 排版失败。";
    } @finally {
        [files removeItemAtURL:directory error:NULL];
    }
    return nil;
}

- (NSOperationQueue *)saveQueue {
    if (!_writes) {
        _writes = [NSOperationQueue new];
        _writes.maxConcurrentOperationCount = 1;
        _writes.qualityOfService = NSQualityOfServiceUserInitiated;
    }
    return _writes;
}
- (void)exportSnapshot:(NSString *)snapshot from:(NSURL *)source to:(NSURL *)target
            completion:(void (^)(NSString *error))completion {
    NSString *ext = target.pathExtension.lowercaseString;
    BOOL pdf = [ext isEqual:@"pdf"];
    BOOL markdown = [ext isEqual:@"md"] || [ext isEqual:@"markdown"];
    if (!source.fileSystemRepresentation || !target.fileSystemRepresentation ||
        (!pdf && !markdown && ![ext isEqual:@"html"]) || [source isEqual:target] ||
        [NSFileManager.defaultManager fileExistsAtPath:target.path]) {
        completion(@"请选择未使用的 Markdown、HTML 或 PDF 文件名。");
        return;
    }
    if (markdown) {
        JMDWriteSource(self.saveQueue,source,snapshot,_active.bom,0,target,^(uint64_t revision, NSString *error) {
            completion(revision ? nil : error ?: @"无法导出 Markdown 副本。");
        });
        return;
    }
    JMDDocument *document = [JMDDocument new];
    document.obsidian = [_defaults boolForKey:@"obsidian"];
    document.interactiveTables = [_defaults boolForKey:@"interactiveTables"];
    if (pdf) document.style = [[JMDStyle alloc] initForPrintWithDefaults:_defaults];
    // No save, tab change, source revision update or preview switch.
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0),^{
        @autoreleasepool {
            if (pdf) {
                JMDLoad *loaded = prepare(document,source,snapshot);
                if (loaded) {
                    jmd_accept(NULL,0,loaded,0);
                    [document.markup loadPrintImages];
                } else if (!document.error) document.error = @"PDF 内容准备失败。";
            } else {
                NSData *bytes = [snapshot dataUsingEncoding:NSUTF8StringEncoding];
                if (!bytes || !jmd_export_html(source.fileSystemRepresentation,(JMDBytes){bytes.bytes,bytes.length},
                        target.fileSystemRepresentation,(__bridge void *)document,fail))
                    document.error = document.error ?: @"无法导出 HTML。";
            }
            dispatch_async(dispatch_get_main_queue(),^{
                completion(document.error ?: (pdf ? writePDF(document,target) : nil));
            });
        }
    });
}
- (void)exportDocument:(id)sender {
    if (!_active || _home || _window.attachedSheet || _text.hasMarkedText || ![_text finishCell:YES]) return;
    BOOL pdf = [sender tag] == 2, markdown = [sender tag] == 0;
    NSSavePanel *panel = [NSSavePanel savePanel];
    panel.title = markdown ? @"导出 Markdown 副本" : pdf ? @"导出 PDF" : @"导出独立 HTML";
    panel.allowedContentTypes = @[markdown ? [UTType typeWithFilenameExtension:@"md"] : pdf ? UTTypePDF : UTTypeHTML];
    panel.message = @"导出当前内容到新文件，保留原文档及其保存状态。";
    NSURL *source = _tab.url;
    NSString *snapshot = self.sourceText;
    if (!_tab.untitled) panel.directoryURL = source.URLByDeletingLastPathComponent;
    NSString *ext = markdown ? @"md" : pdf ? @"pdf" : @"html";
    NSString *base = source.lastPathComponent.stringByDeletingPathExtension;
    if (markdown) base = [base stringByAppendingString:@" - 副本"];
    panel.nameFieldStringValue = [base stringByAppendingPathExtension:ext];
    [panel beginSheetModalForWindow:_window completionHandler:^(NSModalResponse response) {
        if (response != NSModalResponseOK) return;
        NSURL *target = panel.URL;
        if (![target.pathExtension.lowercaseString isEqual:ext]) {
            [self editingError:@"请选择对应的导出格式。"];
            return;
        }
        [self exportSnapshot:snapshot from:source to:target completion:^(NSString *error) {
            if (error) [self editingError:error];
            else [self showCopyFeedback:target];
        }];
    }];
}
- (void)chooseCopy {
    NSSavePanel *panel = [NSSavePanel savePanel];
    if (_tab.untitled) {
        panel.title = @"保存 Markdown 文档";
        panel.message = @"请选择新文件名，已有文件不会被覆盖。";
        panel.nameFieldStringValue = _tab.url.lastPathComponent;
    } else {
        panel.title = @"另存 Markdown 副本";
        panel.message = @"请选择新文件名。当前窗口会继续编辑原文件，已有文件不会被覆盖。";
        panel.directoryURL = _tab.url.URLByDeletingLastPathComponent;
        NSString *name = _tab.url.lastPathComponent;
        panel.nameFieldStringValue = [[name.stringByDeletingPathExtension stringByAppendingString:@" - 副本"]
            stringByAppendingPathExtension:name.pathExtension];
    }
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
    if (!copy && _tab.untitled) { [self chooseCopy]; return; }
    if (!copy && !self.dirty && expected == _active.revision) {
        // A clean tab may still have an ignored external revision. Check
        // explicitly without rewriting an unchanged file or its timestamp.
        JMDFileWatch *watch = _active.watch;
        NSUInteger serial = _edits;
        [watch recheckThen:^{
            if (self->_active.watch != watch || self.home || self->_edits != serial ||
                self.saving || self.window.attachedSheet || self.text.hasMarkedText) return;
            if (watch.revision != expected) [self showComparison:YES];
            else {
                if (self->_tab.recovered) {
                    self->_tab.recovered = NO;
                    [self clearCheckpoint:self->_tab];
                    [self updateSaveIndicator];
                }
                [self finishResolution:YES];
            }
        }];
        return;
    }
    [self writeTab:_tab copy:copy expected:expected automatic:NO];
}
- (void)writeTab:(JMDTab *)tab copy:(NSURL *)copy expected:(uint64_t)expected automatic:(BOOL)automatic {
    if (!automatic) [_text breakUndoCoalescing];
    NSString *snapshot = [self liveText:tab];
    _saving = YES;
    _writingTab = tab;
    [self updateSaveIndicator];
    JMDWriteSource(self.saveQueue,tab.url,snapshot,tab.document.bom,expected,copy,^(uint64_t revision, NSString *error) {
        self->_saving = NO;
        self->_writingTab = nil;
        if (!self.window || ![self->_tabs containsObject:tab]) { [self finishResolution:NO]; return; }
        if (!tab.editor.dirty && (!revision || (copy && !tab.untitled))) [self clearCheckpoint:tab];
        if (automatic && !revision) {
            tab.saveError = error ?: @"源文件已变化，请核对后手动保存。";
            [tab.document.watch recheck];
            [self updateSaveIndicator];
            return;
        }
        if (error || !revision || (copy && !tab.untitled)) {
            [self updateSaveIndicator];
            if (error) [self editingError:error];
            else if (!revision) { [self showComparison:YES]; return; }
            else [self showCopyFeedback:copy];
            [self finishResolution:NO];
            return;
        }
        // A successful first save promotes the same tab, including its
        // live selection, IME and undo stack. No reload of the file.
        BOOL firstSave = tab.untitled;
        BOOL restored = tab.recovered;
        if (firstSave) {
            tab.url = copy;
            tab.key = nil;
            tab.untitled = NO;
            self.window.title = copy.lastPathComponent;
            self.window.representedURL = self.workspace.currentURL = copy;
            self.header.filename.toolTip = copy.path;
            tab.document.watch = [[JMDFileWatch alloc] initWithURL:copy];
            __weak JMDReader *weak = self;
            tab.document.watch.onChange = ^{ [weak diskChanged]; };
            [tab.document.watch start:revision];
        }
        if (firstSave || restored) [self rememberRecent:tab.url];
        // The snapshot can differ from the live editor by the time the
        // disk worker completes, even if the user has just undone an edit.
        [tab.editor saved:snapshot live:[self liveText:tab]];
        if (tab == self->_tab && self.showingSource) self.text.sourceLineBreak = tab.editor.lineBreak;
        tab.document.revision = revision;
        tab.recovered = NO;
        tab.saveError = nil;
        tab.firstEdit = 0;
        [self trackChanges:tab];
        tab.automatic = automatic && !tab.editor.dirty;
        [tab.document.watch resetBaseline:revision];
        if (firstSave) {
            [self refreshTabs];
            tab.editor.needsPreview = YES;
            [self projectSource:NO];
        }
        [self updateSaveIndicator];
        if (!automatic) [self finishResolution:!tab.editor.dirty];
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
    [_comparison showIn:_window url:_tab.url watch:_active.watch style:_style text:self.sourceText source:_showingSource && !self.instant];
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
    if (_text.cellEditor && ![_text finishCell:YES]) return;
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
