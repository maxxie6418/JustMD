#import "TableViewer.h"
#import "Tables.h"
#import "Style.h"

// Keep AppKit's header hit testing, sort descriptors and column resizers.
// Each interior rule belongs to the trailing edge of the preceding column.
@interface JMDGridHeader : NSTableHeaderView
@property(nonatomic) JMDStyle *style;
@property(nonatomic) NSArray<NSAttributedString *> *labels;
@property(nonatomic) CGFloat gutter;
@end

@implementation JMDGridHeader {
    NSInteger _hotDivider;
}
- (instancetype)initWithFrame:(NSRect)frame {
    if ((self = [super initWithFrame:frame])) {
        _hotDivider = -1;
        [self addTrackingArea:[[NSTrackingArea alloc] initWithRect:NSZeroRect
            options:NSTrackingInVisibleRect | NSTrackingMouseEnteredAndExited |
                    NSTrackingMouseMoved | NSTrackingActiveInKeyWindow owner:self userInfo:nil]];
    }
    return self;
}
- (void)updateDivider:(NSEvent *)event {
    NSInteger next = -1;
    if (event) {
        NSPoint point = [self convertPoint:event.locationInWindow fromView:nil];
        NSInteger column = [self columnAtPoint:point];
        if (column >= 0) {
            NSRect frame = [self headerRectOfColumn:column];
            if (fabs(point.x-NSMinX(frame)) <= 4) next = column-1;
            else if (fabs(point.x-NSMaxX(frame)) <= 4 && column+1 < self.tableView.numberOfColumns) next = column;
        }
    }
    if (next == _hotDivider) return;
    if (_hotDivider >= 0) [self setNeedsDisplayInRect:[self headerRectOfColumn:_hotDivider]];
    _hotDivider = next;
    if (next >= 0) [self setNeedsDisplayInRect:[self headerRectOfColumn:next]];
}
- (void)mouseEntered:(NSEvent *)event { [self updateDivider:event]; }
- (void)mouseMoved:(NSEvent *)event { [self updateDivider:event]; }
- (void)mouseExited:(NSEvent *)event { [self updateDivider:nil]; }
- (void)drawRect:(NSRect)rect {
    [_style.background setFill];
    NSRectFill(rect);
    NSTableView *grid = self.tableView;
    NSSortDescriptor *sort = grid.sortDescriptors.firstObject;
    [[grid columnIndexesInRect:rect] enumerateIndexesUsingBlock:^(NSUInteger i, BOOL *stop) {
        NSTableColumn *column = grid.tableColumns[i];
        NSRect frame = [self headerRectOfColumn:i];
        NSRect title = NSInsetRect(frame,self.gutter,0);
        if ([sort.key isEqual:column.identifier]) {
            [column.headerCell drawSortIndicatorWithFrame:frame inView:self ascending:sort.ascending priority:0];
            title.size.width -= 9;
        }
        NSAttributedString *label = self.labels[i];
        title.size.height = ceil(label.size.height);
        title.origin.y = floor(NSMidY(frame)-NSHeight(title)/2);
        [label drawInRect:title];
        if (i+1 < grid.tableColumns.count) {
            BOOL active = self->_hotDivider == (NSInteger)i || self.resizedColumn == (NSInteger)i;
            NSColor *ink = active ? [self.style.accent colorWithAlphaComponent:.55]
                                  : [self.style.foreground colorWithAlphaComponent:.12];
            [ink setFill];
            NSRectFillUsingOperation(NSMakeRect(NSMaxX(frame)-1,0,1,NSHeight(frame)-1),NSCompositingOperationSourceOver);
        }
    }];
    [[_style.foreground colorWithAlphaComponent:.12] setFill];
    NSRectFillUsingOperation(NSMakeRect(0,NSHeight(self.bounds)-1,NSWidth(self.bounds),1),NSCompositingOperationSourceOver);
}
@end

@interface JMDGridRow : NSTableRowView
@property(nonatomic) JMDStyle *style;
@property(nonatomic) BOOL last;
@end

@implementation JMDGridRow
- (instancetype)initWithFrame:(NSRect)frame {
    if ((self = [super initWithFrame:frame])) {
        [self addTrackingArea:[[NSTrackingArea alloc] initWithRect:NSZeroRect
            options:NSTrackingInVisibleRect | NSTrackingMouseEnteredAndExited | NSTrackingActiveInKeyWindow
            owner:self userInfo:nil]];
    }
    return self;
}
- (void)mouseEntered:(NSEvent *)event { self.needsDisplay = YES; }
- (void)mouseExited:(NSEvent *)event { self.needsDisplay = YES; }
- (NSBackgroundStyle)interiorBackgroundStyle { return NSBackgroundStyleNormal; }
- (void)drawBackgroundInRect:(NSRect)rect {
    [super drawBackgroundInRect:rect];
    NSPoint cursor = [self convertPoint:self.window.mouseLocationOutsideOfEventStream fromView:nil];
    if (!self.selected && self.window.keyWindow && NSPointInRect(cursor,self.visibleRect)) {
        [[_style.foreground colorWithAlphaComponent:.025] setFill];
        NSRectFillUsingOperation(rect,NSCompositingOperationSourceOver);
    }
    if (!_last) {
        [[_style.foreground colorWithAlphaComponent:.055] setFill];
        NSRectFillUsingOperation(NSMakeRect(0,NSHeight(self.bounds)-1,NSWidth(self.bounds),1),NSCompositingOperationSourceOver);
    }
}
- (void)drawSelectionInRect:(NSRect)rect {
    [[_style.accent colorWithAlphaComponent:_style.dark ? .25 : .13] setFill];
    NSRectFillUsingOperation(rect,NSCompositingOperationSourceOver);
    [_style.accent setFill];
    NSRectFill(NSMakeRect(0,0,2,NSHeight(self.bounds)));
}
@end

static NSArray<NSString *> *tagNames(NSString *text, NSInteger kind) {
    if (!text.length || text.length > 1024 || (kind != 1 && kind != 2)) return nil;
    NSArray *parts = kind == 2 ? [text componentsSeparatedByString:@","] : @[text];
    if (parts.count > 64) return nil;
    NSMutableArray *names = [NSMutableArray new];
    for (NSString *part in parts) {
        NSString *name = [part stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
        if (name.length) [names addObject:name];
    }
    return names;
}

static CGFloat tagsWidth(NSArray *names, NSFont *font) {
    CGFloat width = 0;
    for (NSString *name in names)
        width += ceil([name sizeWithAttributes:@{NSFontAttributeName:font}].width) + 16 + (width ? 4 : 0);
    return width;
}

// Draw badges only in visible reused fields. The original cell string stays
// available to accessibility, filtering, sort and clipboard operations.
@interface JMDGridValue : NSTextField
@property(nonatomic) NSArray<NSString *> *tags;
@property(nonatomic) BOOL dark;
@end

@implementation JMDGridValue
- (void)drawRect:(NSRect)rect {
    if (!_tags.count) { [super drawRect:rect]; return; }
    CGFloat available = NSWidth(self.bounds);
    CGFloat total = tagsWidth(_tags,self.font);
    CGFloat space = MAX(0, available-total);
    CGFloat x = self.alignment == NSTextAlignmentRight ? space : self.alignment == NSTextAlignmentCenter ? space/2 : 0;
    if (total > available && _tags.count > 1) {
        NSDictionary *attrs = @{NSFontAttributeName:self.font, NSForegroundColorAttributeName:self.textColor};
        NSSize more = [@"…" sizeWithAttributes:attrs];
        [@"…" drawAtPoint:NSMakePoint(available-more.width,floor((NSHeight(self.bounds)-more.height)/2))
            withAttributes:attrs];
        available -= more.width + 4;
    }
    for (NSString *name in _tags) {
        NSUInteger index = JMDTagIndex(name);
        NSDictionary *attrs = @{NSFontAttributeName:self.font, NSForegroundColorAttributeName:JMDTagColor(index,_dark,NO)};
        NSSize size = [name sizeWithAttributes:attrs];
        CGFloat width = MIN(ceil(size.width)+16,available-x);
        if (width < 18 || (x > 0 && width < ceil(size.width)+16)) break;
        NSRect chip = NSMakeRect(x,0,width,NSHeight(self.bounds));
        [JMDTagColor(index,_dark,YES) setFill];
        [[NSBezierPath bezierPathWithRoundedRect:chip xRadius:5 yRadius:5] fill];
        NSRect text = NSInsetRect(chip,8,0);
        text.origin.y = floor((NSHeight(chip)-size.height)/2);
        if (NSWidth(text) < size.width) {
            NSMutableParagraphStyle *p = [NSMutableParagraphStyle new];
            p.lineBreakMode = NSLineBreakByTruncatingTail;
            attrs = @{NSFontAttributeName:self.font, NSForegroundColorAttributeName:JMDTagColor(index,_dark,NO),
                      NSParagraphStyleAttributeName:p};
        }
        [name drawInRect:text withAttributes:attrs];
        x += width + 4;
    }
}
@end

@interface JMDGridCell : NSTableCellView
@property(nonatomic) NSButton *link;
@property(nonatomic) NSColor *divider;
@property(nonatomic) BOOL lastRow;
@end
@implementation JMDGridCell
- (void)drawRect:(NSRect)rect {
    [super drawRect:rect];
    if (!_divider) return;
    [_divider setFill];
    CGFloat inset = _lastRow ? 0 : 1;
    NSRectFillUsingOperation(NSMakeRect(NSMaxX(self.bounds)-1, self.isFlipped ? 0 : inset,
                                        1, NSHeight(self.bounds)-inset), NSCompositingOperationSourceOver);
}
@end

static BOOL webAddress(NSString *text) {
    if (text.length > 4096 || (![text hasPrefix:@"https://"] && ![text hasPrefix:@"http://"])) return NO;
    if ([text rangeOfCharacterFromSet:NSCharacterSet.whitespaceAndNewlineCharacterSet].location != NSNotFound) return NO;
    return [NSURLComponents componentsWithString:text].host.length > 0;
}

BOOL JMDOpenTableAddress(NSString *text) {
    NSURL *url = webAddress(text) ? [NSURL URLWithString:text] : nil;
    return url && [NSWorkspace.sharedWorkspace openURL:url];
}

// Let the system handle ⌘C in the search field. Only intercept it when
// the table itself is the first responder.
@interface JMDTableGrid : NSTableView
@property(nonatomic, weak) JMDTableViewer *viewer;
@end

@implementation JMDTableGrid
- (void)copy:(id)sender { [self.viewer copySelectionToPasteboard:NSPasteboard.generalPasteboard]; }
@end

@interface JMDTableViewer () <NSTableViewDelegate, NSTableViewDataSource>
@end

@implementation JMDTableViewer {
    JMDTable *_table;
    JMDStyle *_style;
    NSFont *_font, *_dateFont, *_medium;
    NSColor *_columnRule;
    NSArray<NSString *> *_values;
    NSArray<NSNumber *> *_sourceRows, *_ordered, *_visible;
    NSPanel *_panel;
    NSTextField *_count;
    NSButton *_copyRows, *_reset;
    NSUInteger _jumpRow, _jumpColumn;
}

- (instancetype)initWithTable:(JMDTable *)table values:(NSArray<NSString *> *)values style:(JMDStyle *)style {
    if (!table.columns || !values.count || values.count % table.columns) return nil;
    if ((self = [super init])) {
        _style = style;
        _table = table;
        _values = values.copy;
        _font = [NSFont systemFontOfSize:MIN(21, MAX(11, round(style.fontSize*(table.enhanced ? .75 : .875))))];
        _medium = [NSFont systemFontOfSize:_font.pointSize weight:table.enhanced ? NSFontWeightMedium : NSFontWeightSemibold];
        _dateFont = [NSFont monospacedSystemFontOfSize:_font.pointSize weight:NSFontWeightRegular];
        _columnRule = [style.foreground colorWithAlphaComponent:style.dark ? .10 : .065];
        NSMutableArray *ids = [NSMutableArray new];
        // Row zero is the header and does not participate in sorting.
        for (NSUInteger row = 1; row < values.count / table.columns; row++) [ids addObject:@(row)];
        _sourceRows = _ordered = _visible = ids.copy;
    }
    return self;
}

- (NSTextAlignment)alignmentForColumn:(NSUInteger)i {
    NSInteger alignment = i < _table.alignments.count ? _table.alignments[i].integerValue : 0;
    return alignment == 1 ? NSTextAlignmentCenter : alignment == 2 ? NSTextAlignmentRight : NSTextAlignmentLeft;
}

- (CGFloat)widthForColumn:(NSUInteger)index {
    CGFloat preferred = index < _table.widths.count ? _table.widths[index].doubleValue : 0;
    if (preferred > 0) return MIN(560, MAX(72, preferred));
    // Never measure an entire large table to establish the initial widths.
    NSUInteger kind = index < _table.kinds.count ? _table.kinds[index].unsignedIntegerValue : 0;
    NSDictionary *attributes = @{NSFontAttributeName:kind == 3 ? _dateFont : _font};
    CGFloat width = 104;
    for (NSUInteger row = 0; row < MIN(25, _sourceRows.count + 1); row++) {
        NSString *sample = _values[row * _table.columns + index];
        if (sample.length > 64) return 320;
        NSArray *tags = row ? tagNames(sample,kind) : nil;
        CGFloat measured = tags.count ? tagsWidth(tags,_medium) : ceil([sample sizeWithAttributes:attributes].width);
        CGFloat padding = row ? (kind == 4 ? 52 : 26) : (_table.enhanced ? 60 : 42);
        width = MAX(width, measured+padding);
    }
    return MIN(320, width);
}

- (NSScrollView *)buildGrid {
    JMDTableGrid *grid = [JMDTableGrid new];
    grid.viewer = self;
    grid.style = NSTableViewStylePlain;
    grid.backgroundColor = _style.background;
    grid.gridStyleMask = NSTableViewGridNone;
    grid.intercellSpacing = NSZeroSize;
    grid.rowSizeStyle = NSTableViewRowSizeStyleCustom;
    CGFloat lineHeight = MAX(_table.enhanced ? 16 : 20, round(_font.pointSize * 1.33));
    grid.rowHeight = MAX(20, lineHeight)+17;
    JMDGridHeader *header = [[JMDGridHeader alloc] initWithFrame:NSMakeRect(0,0,100,lineHeight+17)];
    header.style = _style;
    header.gutter = _table.enhanced ? 12 : 8;
    grid.headerView = header;
    grid.allowsMultipleSelection = YES;
    grid.allowsColumnReordering = NO;
    grid.allowsColumnResizing = YES;
    if (_jumpToCell) {
        grid.target = self;
        grid.doubleAction = @selector(jump:);
        grid.toolTip = @"双击定位到原文单元格";
    }
    grid.columnAutoresizingStyle = NSTableViewNoColumnAutoresizing;
    [grid setAccessibilityLabel:@"只读表格"];
    NSMutableArray *labels = [NSMutableArray new];
    for (NSUInteger i = 0; i < _table.columns; i++) {
        NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:@(i).stringValue];
        column.title = _values[i].length ? _values[i] : [NSString stringWithFormat:@"第 %lu 列",i+1];
        NSMutableParagraphStyle *paragraph = [NSMutableParagraphStyle new];
        paragraph.alignment = _table.enhanced ? NSTextAlignmentLeft : [self alignmentForColumn:i];
        paragraph.lineBreakMode = NSLineBreakByTruncatingTail;
        NSMutableAttributedString *label = [NSMutableAttributedString new];
        if (_table.enhanced) {
            NSString *icon = JMDColumnIcon(_table.kinds[i].unsignedIntegerValue);
            [label appendAttributedString:[[NSAttributedString alloc] initWithString:[icon stringByAppendingString:@" "]
                attributes:@{NSFontAttributeName:_dateFont,NSForegroundColorAttributeName:[_style.secondary colorWithAlphaComponent:.5]}]];
        }
        [label appendAttributedString:[[NSAttributedString alloc] initWithString:column.title
            attributes:@{NSFontAttributeName:_medium,NSForegroundColorAttributeName:_style.foreground}]];
        [label addAttribute:NSParagraphStyleAttributeName value:paragraph range:NSMakeRange(0,label.length)];
        [labels addObject:label];
        column.minWidth = 64;
        column.maxWidth = 2000;
        column.width = [self widthForColumn:i];
        column.resizingMask = NSTableColumnUserResizingMask;
        column.sortDescriptorPrototype = [NSSortDescriptor sortDescriptorWithKey:column.identifier ascending:YES];
        column.headerToolTip = [column.title stringByAppendingString:@" · 点按排序，拖动边界调宽"];
        [grid addTableColumn:column];
    }
    header.labels = labels;
    _grid = grid;
    grid.dataSource = self;
    grid.delegate = self;
    NSScrollView *scroll = [NSScrollView new];
    scroll.hasVerticalScroller = YES;
    scroll.hasHorizontalScroller = YES;
    scroll.autohidesScrollers = YES;
    scroll.backgroundColor = _style.background;
    scroll.borderType = NSNoBorder;
    scroll.documentView = grid;
    return scroll;
}

- (void)showInWindow:(NSWindow *)window {
    if (!window || window.attachedSheet || _panel) return;
    _ordered = _visible = _sourceRows;
    NSRect bounds = (window.screen ?: NSScreen.mainScreen).visibleFrame;
    NSScrollView *scroll = [self buildGrid];
    CGFloat contentWidth = 54;
    for (NSTableColumn *column in _grid.tableColumns)
        contentWidth += column.width + _grid.intercellSpacing.width;
    CGFloat contentHeight = 154 + _visible.count * (_grid.rowHeight+_grid.intercellSpacing.height);
    CGFloat width = MAX(440, MIN(MIN(MIN(1080, MAX(520,contentWidth)), bounds.size.width-48), window.frame.size.width-36));
    CGFloat height = MAX(230, MIN(MIN(MIN(660,contentHeight), bounds.size.height-108), window.frame.size.height-88));
    _panel = [[NSPanel alloc] initWithContentRect:NSMakeRect(0,0,width,height)
        styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskResizable backing:NSBackingStoreBuffered defer:NO];
    _panel.releasedWhenClosed = NO;
    _panel.hidesOnDeactivate = NO;
    _panel.title = _jumpToCell ? @"临时排序与筛选 · 双击定位原文" : @"查看表格";
    _panel.contentMinSize = NSMakeSize(440,230);
    _panel.appearance = [NSAppearance appearanceNamed:_style.dark ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
    _panel.backgroundColor = _style.background;
    _search = [[NSSearchField alloc] initWithFrame:NSMakeRect(16,height-40,width-214,24)];
    _search.autoresizingMask = NSViewWidthSizable | NSViewMinYMargin;
    _search.placeholderString = @"搜索所有列";
    [_search setAccessibilityLabel:@"搜索所有列"];
    _search.sendsSearchStringImmediately = YES;
    _search.target = self;
    _search.action = @selector(filter:);
    _count = [NSTextField labelWithString:@""];
    _count.frame = NSMakeRect(width-192,height-37,176,19);
    _count.autoresizingMask = NSViewMinXMargin | NSViewMinYMargin;
    _count.alignment = NSTextAlignmentRight;
    _count.font = [NSFont monospacedDigitSystemFontOfSize:12 weight:NSFontWeightRegular];
    _count.textColor = _style.secondary;
    scroll.frame = NSMakeRect(16,54,width-32,height-106);
    scroll.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;

    _reset = [NSButton buttonWithTitle:@"恢复原顺序" target:self action:@selector(reset:)];
    _reset.frame = NSMakeRect(10,10,112,32);
    _copyRows = [NSButton buttonWithTitle:@"拷贝所选行" target:self action:@selector(copyRows:)];
    _copyRows.frame = NSMakeRect(width-212,10,112,32);
    _copyRows.autoresizingMask = NSViewMinXMargin;
    NSButton *done = [NSButton buttonWithTitle:@"完成" target:self action:@selector(close:)];
    done.frame = NSMakeRect(width-94,10,84,32);
    done.autoresizingMask = NSViewMinXMargin;
    done.keyEquivalent = @"\033";
    for (NSView *item in @[_search,_count,scroll,_reset,_copyRows,done]) [_panel.contentView addSubview:item];
    [self filter:nil];
    _panel.initialFirstResponder = _grid;
    [window beginSheet:_panel completionHandler:^(NSModalResponse result) {
        self->_panel = nil;
        if (result == NSModalResponseOK && self.jumpToCell)
            self.jumpToCell(self->_jumpRow,self->_jumpColumn);
    }];
}

- (void)jump:(id)sender {
    if (_grid.clickedRow < 0 || _grid.clickedRow >= (NSInteger)_visible.count || _grid.clickedColumn < 0) return;
    _jumpRow = _visible[_grid.clickedRow].unsignedIntegerValue;
    _jumpColumn = _grid.clickedColumn;
    [_panel.sheetParent endSheet:_panel returnCode:NSModalResponseOK];
}
- (void)close:(id)sender { [_panel.sheetParent endSheet:_panel returnCode:NSModalResponseCancel]; }

- (NSInteger)numberOfRowsInTableView:(NSTableView *)grid { return _visible.count; }

- (NSTableRowView *)tableView:(NSTableView *)grid rowViewForRow:(NSInteger)row {
    JMDGridRow *view = [grid makeViewWithIdentifier:@"row" owner:self];
    if (!view) {
        view = [[JMDGridRow alloc] initWithFrame:NSZeroRect];
        view.identifier = @"row";
        view.style = _style;
    }
    view.last = row+1 == grid.numberOfRows;
    return view;
}

- (NSView *)tableView:(NSTableView *)grid viewForTableColumn:(NSTableColumn *)column row:(NSInteger)row {
    JMDGridCell *cell = [grid makeViewWithIdentifier:@"value" owner:self];
    if (!cell) {
        cell = [[JMDGridCell alloc] initWithFrame:NSMakeRect(0,0,128,grid.rowHeight)];
        cell.identifier = @"value";
        JMDGridValue *value = [JMDGridValue labelWithString:@""];
        value.dark = _style.dark;
        value.usesSingleLineMode = YES;
        value.lineBreakMode = NSLineBreakByTruncatingTail;
        value.autoresizingMask = NSViewWidthSizable;
        [cell addSubview:value];
        cell.textField = value;
    }
    NSUInteger i = column.identifier.integerValue;
    cell.divider = i+1 < _table.columns ? _columnRule : nil;
    cell.lastRow = row+1 == grid.numberOfRows;
    cell.needsDisplay = YES;
    NSUInteger index = _visible[row].unsignedIntegerValue * _table.columns + i;
    NSString *text = _values[index];
    cell.toolTip = text;
    text = [text stringByReplacingOccurrencesOfString:@"\u2028" withString:@" · "];
    NSInteger kind = i < _table.kinds.count ? _table.kinds[i].integerValue : 0;
    BOOL link = kind == 4 && _openLinkAt && webAddress(text) && index < _table.cells.count;
    if (link && !cell.link) {
        NSImage *icon = [NSImage imageWithSystemSymbolName:@"arrow.up.right.square" accessibilityDescription:@"打开链接"];
        cell.link = [NSButton buttonWithImage:icon target:self action:@selector(openLink:)];
        cell.link.bordered = NO;
        cell.link.frame = NSMakeRect(12, floor((grid.rowHeight-20)/2), 20, 20);
        cell.link.contentTintColor = _style.accent;
        [cell addSubview:cell.link];
    }
    cell.link.hidden = !link;
    if (link) {
        cell.link.toolTip = text;
        cell.link.tag = _table.cells[index].rangeValue.location;
    }
    JMDGridValue *value = (JMDGridValue *)cell.textField;
    CGFloat gutter = _table.enhanced ? 12 : 8;
    CGFloat x = link ? 38 : gutter, height = ceil(_font.pointSize * 1.33) + 4;
    value.frame = NSMakeRect(x,floor((grid.rowHeight-height)/2),MAX(0,NSWidth(cell.bounds)-x-gutter),height);
    value.tags = tagNames(text,kind);
    value.font = kind == 3 ? _dateFont : value.tags.count ? _medium : _font;
    value.textColor = !text.length || kind == 4 ? _style.secondary : _style.foreground;
    value.stringValue = !text.length && kind ? @"—" : text;
    value.alignment = [self alignmentForColumn:i];
    value.needsDisplay = YES;
    return cell;
}

- (void)openLink:(NSButton *)sender {
    if (_openLinkAt) _openLinkAt(sender.tag);
}

- (void)filter:(id)sender {
    // Preserve selections by source row, never by the old visible index.
    NSMutableIndexSet *ids = [NSMutableIndexSet indexSet];
    [_grid.selectedRowIndexes enumerateIndexesUsingBlock:^(NSUInteger row, BOOL *stop) {
        [ids addIndex:self->_visible[row].unsignedIntegerValue];
    }];
    NSString *query = _search.stringValue;
    if (query.length) {
        NSMutableArray *matches = [NSMutableArray new];
        for (NSNumber *row in _ordered) {
            NSUInteger offset = row.unsignedIntegerValue * _table.columns;
            for (NSUInteger i=0; i<_table.columns; i++) {
                if ([_values[offset+i] localizedStandardContainsString:query]) {
                    [matches addObject:row];
                    break;
                }
            }
        }
        _visible = matches;
    } else _visible = _ordered;
    [_grid reloadData];
    NSMutableIndexSet *selected = [NSMutableIndexSet indexSet];
    if (ids.count) [_visible enumerateObjectsUsingBlock:^(NSNumber *row, NSUInteger i, BOOL *stop) {
        if ([ids containsIndex:row.unsignedIntegerValue]) [selected addIndex:i];
    }];
    [_grid selectRowIndexes:selected byExtendingSelection:NO];
    if (_visible.count) [_grid scrollRowToVisible:selected.count ? selected.firstIndex : 0];
    _count.stringValue = [NSString stringWithFormat:@"%lu / %lu 行 · %lu 列",
                          _visible.count, _sourceRows.count, _table.columns];
    _reset.enabled = _grid.sortDescriptors.count > 0;
    _copyRows.enabled = selected.count > 0;
}

- (void)tableView:(NSTableView *)grid sortDescriptorsDidChange:(NSArray<NSSortDescriptor *> *)old {
    NSSortDescriptor *sort = grid.sortDescriptors.firstObject;
    _ordered = _sourceRows;
    if (sort) {
        NSUInteger i = sort.key.integerValue, columns = _table.columns;
        NSArray<NSString *> *values = _values;
        _ordered = [_sourceRows sortedArrayWithOptions:NSSortStable usingComparator:^NSComparisonResult(NSNumber *a, NSNumber *b) {
            NSString *left = values[a.unsignedIntegerValue*columns+i];
            NSString *right = values[b.unsignedIntegerValue*columns+i];
            return sort.ascending ? [left localizedStandardCompare:right] : [right localizedStandardCompare:left];
        }];
    }
    [self filter:nil];
}

- (void)tableViewSelectionDidChange:(NSNotification *)note { _copyRows.enabled = _grid.numberOfSelectedRows > 0; }
- (void)reset:(id)sender { _grid.sortDescriptors = @[]; }
- (void)copyRows:(id)sender { [self copySelectionToPasteboard:NSPasteboard.generalPasteboard]; }

- (BOOL)copySelectionToPasteboard:(NSPasteboard *)board {
    NSIndexSet *selected = _grid.selectedRowIndexes;
    if (!selected.count) return NO;
    NSMutableString *text = [NSMutableString string];
    [selected enumerateIndexesUsingBlock:^(NSUInteger row, BOOL *stop) {
        if (row != selected.firstIndex) [text appendString:@"\n"];
        NSUInteger offset = self->_visible[row].unsignedIntegerValue * self->_table.columns;
        for (NSUInteger i=0; i<self->_table.columns; i++) {
            if (i) [text appendString:@"\t"];
            [text appendString:self->_values[offset+i]];
        }
    }];
    [board clearContents];
    return [board setString:text forType:NSPasteboardTypeString];
}
@end
