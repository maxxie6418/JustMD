#import "Workspace.h"

// Build only the ancestors of matching documents. The UI keeps stable item
// identities while filtering so a search never opens a different file by row.
@interface JMDTreeItem : NSObject
@property(nonatomic) NSURL *url;
@property(nonatomic) NSMutableArray<JMDTreeItem *> *children;
@property(nonatomic) NSArray<JMDTreeItem *> *visible;
@property(nonatomic, weak) JMDTreeItem *parent;
@property(nonatomic) BOOL collapsed;
@end

@implementation JMDTreeItem
- (void)sort {
    [_children sortUsingComparator:^NSComparisonResult(JMDTreeItem *a, JMDTreeItem *b) {
        if (!!a.children != !!b.children) return a.children ? NSOrderedAscending : NSOrderedDescending;
        return [a.url.lastPathComponent localizedStandardCompare:b.url.lastPathComponent];
    }];
    for (JMDTreeItem *item in _children) if (item.children) [item sort];
}

- (NSUInteger)filter:(NSString *)query {
    if (!_children) return !query.length || [_url.lastPathComponent localizedStandardContainsString:query];
    NSMutableArray *matches = [NSMutableArray array];
    NSUInteger count = 0;
    for (JMDTreeItem *item in _children) {
        NSUInteger n = [item filter:query];
        if (n) [matches addObject:item];
        count += n;
    }
    _visible = matches;
    return count;
}
@end

@interface JMDListing : NSObject
@property(nonatomic) JMDTreeItem *root;
@property(nonatomic) NSMutableDictionary<NSString *, JMDTreeItem *> *items;
@property(nonatomic) NSString *notice;
@property(nonatomic) NSString *error;
@end

@implementation JMDListing
- (JMDTreeItem *)add:(NSURL *)url folder:(BOOL)folder {
    JMDTreeItem *item = _items[url.path];
    if (!item) {
        JMDTreeItem *parent = nil;
        if (_root) {
            NSURL *directory = url.URLByDeletingLastPathComponent;
            if ([directory.path isEqual:url.path]) return nil;
            parent = [self add:directory folder:YES];
            if (!parent) return nil;
        }
        item = [JMDTreeItem new];
        item.url = url;
        if (folder) item.children = [NSMutableArray array];
        _items[url.path] = item;
        item.parent = parent;
        [parent.children addObject:item];
    }
    return item;
}

- (void)scan:(NSURL *)url progress:(NSProgress *)task {
    NSFileManager *manager = NSFileManager.defaultManager;
    NSNumber *directory, *link;
    if (!url.isFileURL || ![url getResourceValue:&directory forKey:NSURLIsDirectoryKey error:NULL]
        || !directory.boolValue || ![url getResourceValue:&link forKey:NSURLIsSymbolicLinkKey error:NULL]
        || link.boolValue || ![manager isReadableFileAtPath:url.path]) {
        _error = @"请选择可读取的本地文件夹。";
        return;
    }
    NSURL *root = url.URLByResolvingSymlinksInPath.URLByStandardizingPath;
    _items = [NSMutableDictionary dictionary];
    _root = [self add:root folder:YES];
    NSArray *keys = @[NSURLIsDirectoryKey, NSURLIsRegularFileKey, NSURLIsSymbolicLinkKey, NSURLIsAliasFileKey];
    __block BOOL skipped = NO;
    NSDirectoryEnumerator *entries = [manager enumeratorAtURL:root includingPropertiesForKeys:keys
        options:NSDirectoryEnumerationSkipsHiddenFiles | NSDirectoryEnumerationSkipsPackageDescendants
        errorHandler:^BOOL(NSURL *failed, NSError *error) {
            if ([failed.URLByStandardizingPath.path isEqual:root.path]) {
                self.error = @"无法读取所选文件夹。";
                return NO;
            }
            skipped = YES;
            return YES;
        }];
    if (!entries) { _error = @"无法读取所选文件夹。"; return; }
    NSUInteger visited = 0, files = 0;
    for (NSURL *file in entries) {
        @autoreleasepool {
            if (task.cancelled) return;
            if (++visited > 50000 || files >= 5000) {
                _notice = @"文件夹过大，仅显示部分文档。";
                break;
            }
            NSDictionary *info = [file resourceValuesForKeys:keys error:NULL];
            if (!info || [info[NSURLIsSymbolicLinkKey] boolValue] || [info[NSURLIsAliasFileKey] boolValue]
                || entries.level > 24) {
                if (!info || entries.level > 24) skipped = YES;
                [entries skipDescendants];
                continue;
            }
            if ([info[NSURLIsDirectoryKey] boolValue] || ![info[NSURLIsRegularFileKey] boolValue]) continue;
            NSString *ext = file.pathExtension.lowercaseString;
            if (![ext isEqual:@"md"] && ![ext isEqual:@"markdown"]) continue;
            // NSDirectoryEnumerator can return /private/var for a /var root.
            if ([self add:file.URLByStandardizingPath folder:NO]) files++;
            else skipped = YES;
        }
    }
    if (!_notice && skipped) _notice = @"部分目录过深或无法访问，已跳过。";
    if (!task.cancelled) [_root sort];
}
@end

@interface JMDFileTree : NSOutlineView
@end
@implementation JMDFileTree
- (void)keyDown:(NSEvent *)event {
    if (event.keyCode == 36 || event.keyCode == 76 || event.keyCode == 49) {
        [self sendAction:self.action to:self.target];
    } else [super keyDown:event];
}
@end

static NSButton *iconButton(NSString *symbol, NSString *label, id target, SEL action) {
    NSImage *icon = [NSImage imageWithSystemSymbolName:symbol accessibilityDescription:label];
    NSButton *button = [NSButton buttonWithImage:icon target:target action:action];
    button.bordered = NO;
    button.toolTip = label;
    [button setAccessibilityLabel:label];
    return button;
}

@interface JMDWorkspace () <NSOutlineViewDataSource, NSOutlineViewDelegate, NSSearchFieldDelegate>
@end

@implementation JMDWorkspace {
    JMDListing *_listing;
    NSProgress *_scan;
    NSTextField *_title, *_count, *_notice;
    NSButton *_open, *_close;
    NSScrollView *_scroll;
    NSColor *_fg, *_secondary, *_accent, *_background;
    BOOL _rebuilding, _dragging;
    CGFloat _dragStart, _startWidth;
}

- (instancetype)initWithFrame:(NSRect)frame {
    if (!(self = [super initWithFrame:frame])) return nil;
    self.clipsToBounds = YES;
    _title = [NSTextField labelWithString:@"文档树"];
    _title.lineBreakMode = NSLineBreakByTruncatingMiddle;
    _title.font = [NSFont systemFontOfSize:12 weight:NSFontWeightSemibold];
    _count = [NSTextField labelWithString:@""];
    _count.font = [NSFont monospacedDigitSystemFontOfSize:11 weight:NSFontWeightRegular];
    _count.alignment = NSTextAlignmentRight;
    _notice = [NSTextField wrappingLabelWithString:@"请选择文件夹。"];
    _notice.font = [NSFont systemFontOfSize:12];
    _open = iconButton(@"folder", @"打开文件夹", self, @selector(changeFolder:));
    _close = iconButton(@"xmark", @"收起文档树", self, @selector(close:));
    _search = [NSSearchField new];
    _search.placeholderString = @"筛选文件名";
    [_search setAccessibilityLabel:@"筛选文件名"];
    _search.font = [NSFont systemFontOfSize:12];
    _search.sendsSearchStringImmediately = YES;
    _search.delegate = self;
    _search.target = self;
    _search.action = @selector(filter:);

    _scroll = [NSScrollView new];
    _scroll.drawsBackground = NO;
    _scroll.hasVerticalScroller = YES;
    _scroll.autohidesScrollers = YES;
    _tree = [JMDFileTree new];
    _tree.headerView = nil;
    _tree.style = NSTableViewStyleInset;
    _tree.backgroundColor = NSColor.clearColor;
    _tree.rowHeight = 25;
    _tree.indentationPerLevel = 12;
    NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:@"file"];
    [_tree addTableColumn:column];
    _tree.outlineTableColumn = column;
    _tree.columnAutoresizingStyle = NSTableViewUniformColumnAutoresizingStyle;
    _tree.dataSource = self;
    _tree.delegate = self;
    _tree.target = self;
    _tree.action = @selector(activate:);
    [_tree setAccessibilityLabel:@"Markdown 文档树"];
    _scroll.documentView = _tree;
    for (NSView *view in @[_title, _count, _open, _close, _search, _scroll, _notice]) [self addSubview:view];
    [self setForeground:NSColor.labelColor secondary:NSColor.secondaryLabelColor
                 accent:NSColor.controlAccentColor background:NSColor.windowBackgroundColor];
    return self;
}

- (void)dealloc { [_scan cancel]; }
- (BOOL)isFlipped { return YES; }
- (BOOL)mouseDownCanMoveWindow { return NO; }
- (void)changeFolder:(id)sender { [self chooseFolder:self.window]; }
- (void)close:(id)sender { if (self.onClose) self.onClose(); }

- (void)chooseFolder:(NSWindow *)window {
    NSOpenPanel *panel = [NSOpenPanel openPanel];
    panel.canChooseFiles = NO;
    panel.canChooseDirectories = YES;
    panel.prompt = @"打开文件夹";
    panel.directoryURL = _rootURL ?: _currentURL.URLByDeletingLastPathComponent;
    __weak JMDWorkspace *workspace = self;
    [panel beginSheetModalForWindow:window completionHandler:^(NSModalResponse result) {
        if (result == NSModalResponseOK) [workspace loadFolder:panel.URL];
    }];
}

- (void)loadFolder:(NSURL *)url {
    [_scan cancel];
    NSProgress *task = _scan = [NSProgress progressWithTotalUnitCount:-1];
    __weak JMDWorkspace *workspace = self;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        @autoreleasepool {
            JMDListing *listing = [JMDListing new];
            [listing scan:url progress:task];
            dispatch_async(dispatch_get_main_queue(), ^{
                JMDWorkspace *view = workspace;
                if (!view || task.cancelled || view->_scan != task) return;
                view->_scan = nil;
                if (listing.error) {
                    if (view.onError) view.onError(listing.error);
                    return;
                }
                view->_listing = listing;
                view->_rootURL = listing.root.url;
                view->_title.stringValue = view.rootURL.lastPathComponent;
                view->_title.toolTip = view.rootURL.path;
                view->_search.stringValue = @"";
                [view filter:nil];
                if (view.onReady) view.onReady();
            });
        }
    });
}

- (void)setForeground:(NSColor *)fg secondary:(NSColor *)secondary
               accent:(NSColor *)accent background:(NSColor *)background {
    _fg = _title.textColor = fg;
    _secondary = _count.textColor = _notice.textColor = secondary;
    _accent = _open.contentTintColor = accent;
    _close.contentTintColor = secondary;
    _background = background;
    self.needsDisplay = YES;
    [_tree reloadData];
    [self selectCurrent];
}

- (void)layout {
    [super layout];
    CGFloat w = self.bounds.size.width, h = self.bounds.size.height;
    _open.frame = NSMakeRect(9, 9, 21, 21);
    _title.frame = NSMakeRect(35, 11, MAX(0, w - 123), 20);
    _count.frame = NSMakeRect(w - 84, 12, 49, 18);
    _close.frame = NSMakeRect(w - 30, 9, 20, 20);
    _search.frame = NSMakeRect(12, 39, MAX(0, w - 24), 24);
    CGFloat notice = _notice.hidden ? 0 : 42;
    _notice.frame = NSMakeRect(14, 81, MAX(0, w - 28), notice);
    _scroll.frame = NSMakeRect(0, 76 + notice, MAX(0, w - 6), MAX(0, h - 76 - notice));
    [_tree sizeLastColumnToFit];
    [self.window invalidateCursorRectsForView:self];
}

- (void)drawRect:(NSRect)dirtyRect {
    [_background setFill];
    NSRectFill(NSIntersectionRect(dirtyRect, self.bounds));
    [[_secondary colorWithAlphaComponent:.17] setFill];
    NSRectFillUsingOperation(NSMakeRect(0, 72, self.bounds.size.width, 1), NSCompositingOperationSourceOver);
    NSRectFillUsingOperation(NSMakeRect(self.bounds.size.width - 1, 0, 1, self.bounds.size.height), NSCompositingOperationSourceOver);
}

- (void)resetCursorRects {
    [super resetCursorRects];
    [self addCursorRect:NSMakeRect(self.bounds.size.width - 6, 0, 6, self.bounds.size.height)
                 cursor:NSCursor.resizeLeftRightCursor];
}
- (void)mouseDown:(NSEvent *)event {
    if ([self convertPoint:event.locationInWindow fromView:nil].x < self.bounds.size.width - 6) return;
    _dragging = YES;
    _dragStart = event.locationInWindow.x;
    _startWidth = self.bounds.size.width;
}
- (void)mouseDragged:(NSEvent *)event {
    if (!_dragging || !self.onResize) return;
    self.onResize(MIN(460, MAX(180, round(_startWidth + event.locationInWindow.x - _dragStart))));
    _count.stringValue = [NSString stringWithFormat:@"%.0f px", self.bounds.size.width];
}
- (void)mouseUp:(NSEvent *)event {
    if (_dragging) _count.stringValue = [NSString stringWithFormat:@"%lu md", _fileCount];
    _dragging = NO;
}

- (void)filter:(id)sender {
    NSString *query = [_search.stringValue stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    NSUInteger count = [_listing.root filter:query];
    if (!query.length) _fileCount = count;
    _count.stringValue = [NSString stringWithFormat:@"%lu md", count];
    _notice.stringValue = count ? (_listing.notice ?: @"")
        : (_fileCount ? @"没有匹配的文件。" : (_listing.notice ?: @"此文件夹没有 Markdown 文档。"));
    _notice.hidden = !_notice.stringValue.length;
    self.needsLayout = YES;
    _rebuilding = YES;
    [_tree reloadData];
    [_tree expandItem:nil expandChildren:YES];
    if (!query.length) {
        for (JMDTreeItem *item in _listing.items.allValues)
            if (item.collapsed) [_tree collapseItem:item];
    }
    _rebuilding = NO;
    [_tree scrollPoint:NSZeroPoint];
    [self selectCurrent];
}
- (void)setCurrentURL:(NSURL *)url {
    _currentURL = url.copy;
    [self selectCurrent];
}
- (void)selectCurrent {
    [_tree deselectAll:nil];
    if (!_currentURL || !_listing) return;
    JMDTreeItem *file = _listing.items[_currentURL.URLByStandardizingPath.path];
    if (!file || file.children || ![file.parent.visible containsObject:file]) return;
    for (JMDTreeItem *parent = file.parent; parent && parent != _listing.root; parent = parent.parent)
        [_tree expandItem:parent];
    NSInteger row = [_tree rowForItem:file];
    if (row >= 0) {
        [_tree selectRowIndexes:[NSIndexSet indexSetWithIndex:row] byExtendingSelection:NO];
        [_tree scrollRowToVisible:row];
    }
}
- (void)activate:(id)sender {
    if (_tree.selectedRow < 0) return;
    JMDTreeItem *item = [_tree itemAtRow:_tree.selectedRow];
    if (item.children) {
        if ([_tree isItemExpanded:item]) [_tree collapseItem:item];
        else [_tree expandItem:item];
    } else if (item && self.onOpen) {
        NSURL *target = item.url.URLByResolvingSymlinksInPath;
        if (![target.path isEqual:item.url.path]) {
            if (self.onError) self.onError(@"文件路径已更改，请重新打开文件夹。");
            return;
        }
        self.onOpen(item.url);
    }
}

- (NSInteger)outlineView:(NSOutlineView *)tree numberOfChildrenOfItem:(JMDTreeItem *)item {
    return (item ?: _listing.root).visible.count;
}
- (id)outlineView:(NSOutlineView *)tree child:(NSInteger)index ofItem:(JMDTreeItem *)item {
    return (item ?: _listing.root).visible[index];
}
- (BOOL)outlineView:(NSOutlineView *)tree isItemExpandable:(JMDTreeItem *)item {
    return item.children != nil;
}
- (void)outlineViewItemDidCollapse:(NSNotification *)note {
    JMDTreeItem *item = note.userInfo[@"NSObject"];
    if (!_rebuilding && !_search.stringValue.length) item.collapsed = YES;
}
- (void)outlineViewItemDidExpand:(NSNotification *)note {
    JMDTreeItem *item = note.userInfo[@"NSObject"];
    if (!_rebuilding && !_search.stringValue.length) item.collapsed = NO;
}

- (NSView *)outlineView:(NSOutlineView *)tree viewForTableColumn:(NSTableColumn *)column item:(JMDTreeItem *)item {
    NSTableCellView *cell = [tree makeViewWithIdentifier:@"file" owner:self];
    if (!cell) {
        cell = [[NSTableCellView alloc] initWithFrame:NSMakeRect(0, 0, 150, 25)];
        cell.identifier = @"file";
        NSImageView *icon = [[NSImageView alloc] initWithFrame:NSMakeRect(0, 5, 15, 15)];
        [cell addSubview:icon];
        cell.imageView = icon;
        NSTextField *label = [NSTextField labelWithString:@""];
        label.frame = NSMakeRect(20, 4, 130, 17);
        label.lineBreakMode = NSLineBreakByTruncatingMiddle;
        label.autoresizingMask = NSViewWidthSizable;
        label.font = [NSFont systemFontOfSize:12];
        [cell addSubview:label];
        cell.textField = label;
    }
    cell.imageView.image = [NSImage imageWithSystemSymbolName:item.children ? @"folder" : @"doc"
                                       accessibilityDescription:nil];
    cell.imageView.contentTintColor = item.children ? _accent : _secondary;
    cell.textField.stringValue = item.url.lastPathComponent;
    cell.textField.textColor = _fg;
    cell.toolTip = item.url.path;
    return cell;
}
@end
