#import "TableViewer.h"
#import "Tables.h"
#import "Style.h"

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
    NSFont *_font, *_dateFont;
    NSColor *_tint;
    NSArray<NSString *> *_values;
    NSArray<NSNumber *> *_sourceRows, *_ordered, *_visible;
    NSPanel *_panel;
    NSTextField *_count;
    NSButton *_copyRows, *_reset;
}

- (instancetype)initWithTable:(JMDTable *)table values:(NSArray<NSString *> *)values style:(JMDStyle *)style {
    if (!table.columns || !values.count || values.count % table.columns) return nil;
    if ((self = [super init])) {
        _style = style;
        _table = table;
        _values = values.copy;
        _font = [NSFont systemFontOfSize:MIN(20, MAX(13, style.fontSize - 1))];
        _dateFont = [NSFont monospacedDigitSystemFontOfSize:_font.pointSize weight:NSFontWeightRegular];
        _tint = [style.background blendedColorWithFraction:.11 ofColor:style.accent] ?: style.chrome;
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
    NSDictionary *attributes = @{NSFontAttributeName:_font};
    CGFloat width = 104;
    for (NSUInteger row = 0; row < MIN(25, _sourceRows.count + 1); row++) {
        NSString *sample = _values[row * _table.columns + index];
        if (sample.length > 64) return 320;
        width = MAX(width, ceil([sample sizeWithAttributes:attributes].width) + (row ? 26 : 42));
    }
    return MIN(320, width);
}

- (NSScrollView *)buildGrid {
    JMDTableGrid *grid = [JMDTableGrid new];
    grid.viewer = self;
    grid.style = NSTableViewStylePlain;
    grid.backgroundColor = _style.background;
    grid.gridColor = _style.separator;
    grid.gridStyleMask = NSTableViewSolidHorizontalGridLineMask | NSTableViewSolidVerticalGridLineMask;
    grid.rowSizeStyle = NSTableViewRowSizeStyleCustom;
    grid.rowHeight = ceil(_font.pointSize * 1.9);
    grid.allowsMultipleSelection = YES;
    grid.allowsColumnReordering = NO;
    grid.allowsColumnResizing = YES;
    grid.columnAutoresizingStyle = NSTableViewNoColumnAutoresizing;
    [grid setAccessibilityLabel:@"只读表格"];
    for (NSUInteger i = 0; i < _table.columns; i++) {
        NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:@(i).stringValue];
        column.title = _values[i].length ? _values[i] : [NSString stringWithFormat:@"第 %lu 列",i+1];
        column.headerCell.alignment = [self alignmentForColumn:i];
        column.minWidth = 64;
        column.maxWidth = 2000;
        column.width = [self widthForColumn:i];
        column.resizingMask = NSTableColumnUserResizingMask;
        column.sortDescriptorPrototype = [NSSortDescriptor sortDescriptorWithKey:column.identifier ascending:YES];
        column.headerToolTip = [column.title stringByAppendingString:@" · 点按排序，拖动边界调宽"];
        [grid addTableColumn:column];
    }
    _grid = grid;
    grid.dataSource = self;
    grid.delegate = self;
    NSScrollView *scroll = [NSScrollView new];
    scroll.hasVerticalScroller = YES;
    scroll.hasHorizontalScroller = YES;
    scroll.autohidesScrollers = YES;
    scroll.backgroundColor = _style.background;
    scroll.borderType = NSLineBorder;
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
    _panel.title = @"查看表格";
    _panel.contentMinSize = NSMakeSize(440,230);
    _panel.appearance = [NSAppearance appearanceNamed:_style.dark ? NSAppearanceNameDarkAqua : NSAppearanceNameAqua];
    _panel.backgroundColor = _style.chrome;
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
    }];
}

- (void)close:(id)sender { [_panel.sheetParent endSheet:_panel]; }

- (NSInteger)numberOfRowsInTableView:(NSTableView *)grid { return _visible.count; }

- (NSView *)tableView:(NSTableView *)grid viewForTableColumn:(NSTableColumn *)column row:(NSInteger)row {
    NSTableCellView *cell = [grid makeViewWithIdentifier:@"value" owner:self];
    if (!cell) {
        cell = [[NSTableCellView alloc] initWithFrame:NSMakeRect(0,0,128,grid.rowHeight)];
        cell.identifier = @"value";
        NSTextField *value = [NSTextField labelWithString:@""];
        value.usesSingleLineMode = YES;
        value.lineBreakMode = NSLineBreakByTruncatingTail;
        CGFloat height = ceil(_font.pointSize * 1.4);
        value.frame = NSMakeRect(7,floor((grid.rowHeight-height)/2),114,height);
        value.autoresizingMask = NSViewWidthSizable;
        [cell addSubview:value];
        cell.textField = value;
    }
    NSUInteger i = column.identifier.integerValue;
    NSString *text = _values[_visible[row].unsignedIntegerValue * _table.columns + i];
    cell.toolTip = text;
    text = [text stringByReplacingOccurrencesOfString:@"\u2028" withString:@" · "];
    NSInteger kind = i < _table.kinds.count ? _table.kinds[i].integerValue : 0;
    cell.textField.font = kind == 3 ? _dateFont : _font;
    cell.textField.textColor = kind == 4 ? _style.accent : _style.foreground;
    NSTextAlignment alignment = [self alignmentForColumn:i];
    if (kind == 1 || kind == 2) {
        NSMutableParagraphStyle *paragraph = [NSMutableParagraphStyle new];
        paragraph.alignment = alignment;
        paragraph.lineBreakMode = NSLineBreakByTruncatingTail;
        cell.textField.attributedStringValue = [[NSAttributedString alloc] initWithString:text
            attributes:@{NSFontAttributeName:_font, NSForegroundColorAttributeName:_style.foreground,
                         NSBackgroundColorAttributeName:_tint, NSParagraphStyleAttributeName:paragraph}];
    } else cell.textField.stringValue = text;
    cell.textField.alignment = alignment;
    return cell;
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
