#import "Reader.h"
#import "Core.h"
#import "CellPicker.h"
#import "TableViewer.h"
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

NSString *JMDFormatName(JMDFormat command) {
    switch (command) {
        case JMDFmtBold: return @"加粗";
        case JMDFmtItalic: return @"斜体";
        case JMDFmtStrike: return @"删除线";
        case JMDFmtHighlight: return @"高亮";
        case JMDFmtCode: return @"行内代码";
        case JMDFmtQuote: return @"引用块";
        case JMDFmtBullet: return @"无序列表";
        case JMDFmtOrdered: return @"有序列表";
        case JMDFmtTask: return @"任务列表";
        case JMDFmtRule: return @"分割线";
        case JMDFmtFence: return @"插入代码块";
        case JMDFmtMermaid: return @"插入 Mermaid 图表";
        case JMDFmtTable: return @"插入 Markdown 表格";
        case JMDFmtLink: return @"插入或编辑链接";
        case JMDFmtH1: return @"一级标题";
        case JMDFmtH2: return @"二级标题";
        case JMDFmtH3: return @"三级标题";
        case JMDFmtH4: return @"四级标题";
        case JMDFmtH5: return @"五级标题";
        case JMDFmtH6: return @"六级标题";
        case JMDFmtImage: return @"插入图片…";
        case JMDFmtEmoji: return @"插入 Emoji…";
        case JMDFmtTheme: return @"主题风格";
        case JMDFmtSize: return @"正文与段落";
        default: return @"";
    }
}

void JMDAddFormatItems(NSMenu *menu, id target) {
    const JMDFormat commands[] = {
        JMDFmtBold, JMDFmtItalic, JMDFmtStrike, JMDFmtHighlight, JMDFmtCode, JMDFmtLink, 0,
        JMDFmtH1, JMDFmtH2, JMDFmtH3, JMDFmtH4, JMDFmtH5, JMDFmtH6, 0,
        JMDFmtQuote, JMDFmtBullet, JMDFmtOrdered, JMDFmtTask, JMDFmtRule, 0,
        JMDFmtFence, JMDFmtMermaid, JMDFmtTable, JMDFmtImage, JMDFmtEmoji,
    };
    for (NSUInteger i=0; i<sizeof(commands)/sizeof(*commands); ++i) {
        JMDFormat cmd = commands[i];
        if (!cmd) { [menu addItem:NSMenuItem.separatorItem]; continue; }
        NSString *key = cmd == JMDFmtBold ? @"b" : cmd == JMDFmtItalic ? @"i" : cmd == JMDFmtLink ? @"k" : @"";
        NSMenuItem *item = [menu addItemWithTitle:JMDFormatName(cmd) action:@selector(formatMarkdown:) keyEquivalent:key];
        item.target = target;
        item.tag = cmd;
    }
}

void JMDAddToolbarItems(NSMenu *menu, id target) {
    NSMenuItem *root = [menu addItemWithTitle:@"编辑工具栏" action:nil keyEquivalent:@""];
    root.submenu = [[NSMenu alloc] initWithTitle:root.title];
    NSArray *labels = @[@"底部浮动", @"固定顶部", @"隐藏"];
    for (NSUInteger i=0; i<labels.count; ++i) {
        NSMenuItem *item = [root.submenu addItemWithTitle:labels[i] action:@selector(chooseToolbar:) keyEquivalent:@""];
        item.target = target;
        item.tag = i;
    }
}

// Never let a live NSTextView mutation invalidate bytes borrowed by Rust.
@interface JMDReplacement : NSObject
@property(nonatomic, copy) NSString *text;
@property(nonatomic) NSRange range, selection;
- (BOOL)applyTo:(JMDTextView *)view;
@end

@implementation JMDReplacement
- (BOOL)applyTo:(JMDTextView *)view {
    return self.text && [view applyReplacement:self.text range:self.range selection:self.selection];
}
@end

static void capture(void *ctx, JMDSpan range, JMDBytes text, JMDSpan selection) {
    JMDReplacement *edit = (__bridge JMDReplacement *)ctx;
    edit.text = text.length ? [[NSString alloc] initWithBytes:text.data length:text.length encoding:NSUTF8StringEncoding] : @"";
    edit.range = NSMakeRange(range.start,range.length);
    edit.selection = NSMakeRange(selection.start,selection.length);
}

static JMDSpan selected(JMDTextView *view) {
    NSRange range = view.selectedRange;
    return (JMDSpan){range.location, range.length};
}

@implementation JMDTextView (Commands)
- (BOOL)runFormat:(JMDFormat)command {
    if (!self.editable || self.hasMarkedText || self.selectedRanges.count != 1) return NO;
    NSData *source = [self.string dataUsingEncoding:NSUTF8StringEncoding];
    if (!source) return NO;
    JMDReplacement *edit = [JMDReplacement new];
    jmd_format((JMDBytes){source.bytes,source.length},selected(self),command,(__bridge void *)edit,capture);
    return [edit applyTo:self];
}

- (BOOL)insertImageURL:(NSURL *)url {
    if (!self.editable || self.hasMarkedText || !url.isFileURL || !self.window.representedURL ||
        ![[UTType typeWithFilenameExtension:url.pathExtension] conformsToType:UTTypeImage]) return NO;
    NSData *source = [self.string dataUsingEncoding:NSUTF8StringEncoding];
    if (!source) return NO;
    JMDReplacement *edit = [JMDReplacement new];
    jmd_insert_image((JMDBytes){source.bytes,source.length},selected(self),
                     self.window.representedURL.fileSystemRepresentation,url.fileSystemRepresentation,
                     (__bridge void *)edit,capture);
    return [edit applyTo:self];
}
- (BOOL)editProperty:(NSString *)key value:(NSString *)value {
    if (!self.instantLayout || self.hasMarkedText) return NO;
    NSData *source = [self.string dataUsingEncoding:NSUTF8StringEncoding];
    NSData *keyData = [key dataUsingEncoding:NSUTF8StringEncoding];
    NSData *valueData = [value dataUsingEncoding:NSUTF8StringEncoding];
    if (!source || !keyData || !valueData) return NO;
    JMDReplacement *edit = [JMDReplacement new];
    jmd_set_property((JMDBytes){source.bytes,source.length},(JMDBytes){keyData.bytes,keyData.length},
                     (JMDBytes){valueData.bytes,valueData.length},(__bridge void *)edit,capture);
    return [edit applyTo:self];
}
@end

@implementation JMDReader (Commands)
- (BOOL)canFormat {
    return self.showingSource && !self.home && !self.text.hasMarkedText && !self.text.cellEditor && !self.window.attachedSheet &&
           self.text.editable && self.text.selectedRanges.count == 1;
}
- (void)chooseToolbar:(id)sender {
    if (self.home || self.window.attachedSheet || self.text.hasMarkedText) return;
    if (self.focused) [self setPreference:@"focusToolbar" value:NO];
    else [self setPreference:@"toolbarMode" value:[sender tag]];
    [self.window makeFirstResponder:self.text];
}
- (void)formatMarkdown:(id)sender {
    if (!self.canFormat) return;
    JMDFormat cmd = [sender tag];
    if (cmd == JMDFmtTheme) { [self toggleAppearance:nil]; return; }
    if (cmd == JMDFmtSize) { [self showFontSize]; return; }
    if (![self.window makeFirstResponder:self.text]) return;
    if (cmd == JMDFmtEmoji) { [NSApp orderFrontCharacterPalette:nil]; return; }
    if (cmd == JMDFmtImage) {
        NSURL *document = self.window.representedURL;
        NSRange selection = self.text.selectedRange;
        NSOpenPanel *panel = [NSOpenPanel openPanel];
        panel.allowedContentTypes = @[UTTypeImage];
        panel.directoryURL = document.URLByDeletingLastPathComponent;
        [panel beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse response) {
            if ((self.window.representedURL && ![self.window.representedURL isEqual:document]) || !self.canFormat) return;
            [self.window makeFirstResponder:self.text];
            if (response != NSModalResponseOK || !NSEqualRanges(selection,self.text.selectedRange)) return;
            [self insertImage:panel.URL bitmap:nil];
        }];
        return;
    }
    if (![self.text runFormat:cmd]) NSBeep();
}
@end

@interface JMDCellField : NSTextField <NSTextFieldDelegate>
@property(nonatomic, weak) JMDTextView *owner;
@property(nonatomic, copy) NSString *original;
@property(nonatomic) BOOL finishing;
@property(nonatomic) NSRange range;
@end

@implementation JMDCellField
- (BOOL)control:(NSControl *)control textView:(NSTextView *)editor doCommandBySelector:(SEL)command {
    if (editor.hasMarkedText) return NO;
    BOOL next = command == @selector(insertTab:), previous = command == @selector(insertBacktab:);
    if (!next && !previous && command != @selector(insertNewline:) && command != @selector(cancelOperation:)) return NO;
    JMDTextView *view = _owner;
    if (![view finishCell:command != @selector(cancelOperation:)]) return YES;
    [view.window makeFirstResponder:view];
    if ((next || previous) && [view runTable:next ? JMDNextCell : JMDPreviousCell argument:nil])
        [view selectCellAt:view.selectedRange.location editing:YES];
    return YES;
}
- (void)controlTextDidEndEditing:(NSNotification *)note {
    if (!_finishing) [_owner finishCell:YES];
}
@end

@interface JMDCellInfo : NSObject
@property(nonatomic) JMDCellTarget target;
@property(nonatomic) NSRange range;
@property(nonatomic, copy) NSString *text, *options;
@property(nonatomic) NSUInteger kind, width;
@end
@implementation JMDCellInfo
@end

static NSString *readString(JMDBytes bytes) {
    return bytes.length ? [[NSString alloc] initWithBytes:bytes.data length:bytes.length encoding:NSUTF8StringEncoding] : @"";
}
static void readCell(void *ctx, JMDCellTarget target, JMDBytes text) {
    JMDCellInfo *cell = (__bridge JMDCellInfo *)ctx;
    cell.target = target;
    cell.range = NSMakeRange(target.range.start,target.range.length);
    cell.text = readString(text);
}
static void readColumn(void *ctx, uint8_t kind, uint16_t width, JMDBytes options) {
    JMDCellInfo *cell = (__bridge JMDCellInfo *)ctx;
    cell.kind = kind;
    cell.width = width;
    cell.options = readString(options);
}
static void readSelection(void *ctx, const uint8_t *bytes, size_t length) {
    JMDCellInfo *cell = (__bridge JMDCellInfo *)ctx;
    cell.text = readString((JMDBytes){bytes,length});
}
static BOOL enabled(JMDTextView *view) {
    JMDReader *reader = (JMDReader *)view.delegate;
    return [reader isKindOfClass:JMDReader.class] && [reader.defaults boolForKey:@"interactiveTables"];
}
static BOOL possibleCell(JMDTextView *view, NSUInteger at) {
    if (!view.instantLayout || !view.editable || view.hasMarkedText || at > view.string.length) return NO;
    NSRange line = [view.string lineRangeForRange:NSMakeRange(at,0)];
    return [view.string rangeOfString:@"|" options:0 range:line].location != NSNotFound;
}
static JMDCellInfo *readCellAt(NSString *string, NSUInteger at, BOOL withColumn) {
    __attribute__((objc_precise_lifetime)) NSData *source = [string dataUsingEncoding:NSUTF8StringEncoding];
    JMDBytes bytes = {source.bytes,source.length};
    JMDCellInfo *cell = [JMDCellInfo new];
    jmd_table_cell(bytes,at,(__bridge void *)cell,readCell);
    if (!cell.text) return nil;
    if (withColumn) jmd_table_column(bytes,at,(__bridge void *)cell,readColumn);
    return cell;
}
static JMDCellInfo *cellAt(JMDTextView *view, NSUInteger at, BOOL withColumn) {
    if (!possibleCell(view,at)) return nil;
    return readCellAt(view.string,at,withColumn && enabled(view));
}

@implementation JMDTextView (Tables)
- (BOOL)runTable:(JMDTableAction)action argument:(NSString *)value {
    if (!possibleCell(self,self.selectedRange.location)) return NO;
    NSData *source = [self.string dataUsingEncoding:NSUTF8StringEncoding];
    NSData *arg = [value dataUsingEncoding:NSUTF8StringEncoding];
    if (!source || (value && !arg)) return NO;
    JMDReplacement *edit = [JMDReplacement new];
    jmd_table_edit((JMDBytes){source.bytes,source.length},self.selectedRange.location,action,
                   (JMDBytes){arg.bytes,arg.length},(__bridge void *)edit,capture);
    return [edit applyTo:self];
}
- (NSString *)copyCells {
    if (!self.selectedRange.length || !possibleCell(self,self.selectedRange.location)) return nil;
    NSData *source = [self.string dataUsingEncoding:NSUTF8StringEncoding];
    JMDCellInfo *cell = [JMDCellInfo new];
    jmd_table_copy((JMDBytes){source.bytes,source.length},selected(self),(__bridge void *)cell,readSelection);
    return cell.text;
}
- (BOOL)pasteCellsIfSelected:(NSString *)text {
    NSRange selection = self.selectedRange;
    JMDCellInfo *cell = cellAt(self,selection.location,NO);
    if (!cell || self.selectedRanges.count != 1) return NO;
    BOOL matrix = [text containsString:@"\t"] || [text containsString:@"\n"] || [text containsString:@"\r"];
    if (!NSEqualRanges(selection,cell.range)) {
        // Keep native text replacement for a partial selection or a range
        // spanning prose and a table. A caret can still receive a TSV block.
        if (!selection.length) {
            if (!matrix) return NO;
        } else {
            JMDCellInfo *end = cellAt(self,NSMaxRange(selection),NO);
            if (!end || cell.target.table != end.target.table || NSEqualRanges(cell.range,end.range)) return NO;
            if (end.target.column < cell.target.column) {
                NSString *start = [NSString stringWithFormat:@"%lu,%lu",cell.target.row,end.target.column];
                if (![self runTable:JMDJumpToCell argument:start]) { NSBeep(); return YES; }
            }
        }
    }
    JMDTableAction action = matrix ? JMDPasteCells : enabled(self) ? JMDSetTypedCell : JMDSetCell;
    // A rejected grid edit must never fall through to a raw paste into GFM.
    if (![self runTable:action argument:text]) {
        self.selectedRange = selection;
        NSBeep();
    }
    return YES;
}
- (BOOL)finishCell:(BOOL)commit {
    JMDCellField *field = (JMDCellField *)self.cellEditor;
    if (!field || field.finishing) return YES;
    NSTextView *editor = (NSTextView *)field.currentEditor;
    if (editor.hasMarkedText) return NO;
    field.finishing = YES;
    NSString *value = editor.string ?: field.stringValue;
    if (commit && ![value isEqual:field.original]) {
        self.selectedRange = field.range;
        if (![self runTable:enabled(self) ? JMDSetTypedCell : JMDSetCell argument:value]) {
            field.finishing = NO;
            field.textColor = NSColor.systemRedColor;
            field.toolTip = @"无法写入，请检查列类型、日期或网址。Esc 取消。";
            [field.window makeFirstResponder:field];
            NSBeep();
            return NO;
        }
    }
    field.delegate = nil;
    [field abortEditing];
    [field removeFromSuperview];
    self.cellEditor = nil;
    return YES;
}
- (BOOL)selectCellAt:(NSUInteger)at editing:(BOOL)edit {
    if (!self.instantLayout || self.cellEditor) return NO;
    JMDCellInfo *cell = cellAt(self,at,edit);
    if (!cell) return NO;
    [self.window makeFirstResponder:self];
    self.selectedRange = cell.range;
    if (!edit) return YES;
    [self clearTableHover];
    [self scrollRangeToVisible:cell.range];
    if (cell.target.row && cell.kind >= 1 && cell.kind <= 3) {
        JMDInstantLayout *layout = self.instantLayout;
        NSString *source = self.string.copy;
        JMDChooseCell(self.window,cell.kind,cell.text,cell.options,^(NSString *value) {
            if (layout != self.instantLayout || !enabled(self) || !NSEqualRanges(cell.range,self.selectedRange) ||
                ![source isEqual:self.string]) return;
            [self.window makeFirstResponder:self];
            if (![value isEqual:cell.text] && ![self runTable:JMDSetTypedCell argument:value]) NSBeep();
        });
        return YES;
    }
    NSRect screen = [self firstRectForCharacterRange:cell.range actualRange:NULL];
    NSRect box = [self convertRect:[self.window convertRectFromScreen:screen] fromView:nil];
    CGFloat width = MIN(NSWidth(self.visibleRect)-12,MAX(156,NSWidth(box)+18));
    CGFloat x = MAX(NSMinX(self.visibleRect)+6,MIN(NSMinX(box)-4,NSMaxX(self.visibleRect)-width-6));
    JMDCellField *field = [[JMDCellField alloc] initWithFrame:NSMakeRect(x,NSMinY(box)-2,width,26)];
    field.stringValue = field.original = cell.text;
    field.range = cell.range;
    field.owner = self;
    field.delegate = field;
    field.placeholderString = @[@"单元格", @"单选", @"多选，用逗号分隔", @"YYYY-MM-DD", @"https://"][MIN(4,cell.kind)];
    [field setAccessibilityLabel:@"编辑 Markdown 单元格"];
    field.usesSingleLineMode = YES;
    field.bezelStyle = NSTextFieldRoundedBezel;
    self.cellEditor = field;
    [self addSubview:field];
    [field selectText:nil];
    return YES;
}
- (void)cellCommand:(NSMenuItem *)item {
    if (self.hasMarkedText || !self.instantLayout || self.window.attachedSheet) return;
    JMDCellInfo *cell = item.representedObject;
    self.selectedRange = cell.range;
    if (item.tag == JMDViewTable) {
        [(JMDReader *)self.delegate viewTable:cell.target.table];
        return;
    }
    if (item.tag == JMDOpenAddress) {
        if (!enabled(self) || !JMDOpenTableAddress(cell.text)) NSBeep();
        return;
    }
    if (item.tag == JMDClearCell) {
        if (![self runTable:JMDSetCell argument:@""]) NSBeep();
        return;
    }
    if (item.tag == JMDSetCell) {
        [self selectCellAt:cell.range.location editing:YES];
        return;
    }
    if (item.tag == JMDColumnOptions || item.tag == JMDColumnWidth) {
        BOOL width = item.tag == JMDColumnWidth;
        NSAlert *dialog = [NSAlert new];
        dialog.messageText = width ? @"设置列宽" : @"设置标签选项";
        dialog.informativeText = width ? @"输入 72–560，留空恢复自动宽度。" : @"每行一个选项。";
        [dialog addButtonWithTitle:@"应用"];
        [dialog addButtonWithTitle:@"取消"].keyEquivalent = @"\e";
        NSTextField *input = [[NSTextField alloc] initWithFrame:NSMakeRect(0,0,280,width ? 24 : 96)];
        input.stringValue = width ? (cell.width ? @(cell.width).stringValue : @"") : cell.options ?: @"";
        input.usesSingleLineMode = width;
        dialog.accessoryView = input;
        dialog.window.initialFirstResponder = input;
        [dialog beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse result) {
            if (result != NSAlertFirstButtonReturn || !self.instantLayout || !NSEqualRanges(self.selectedRange,cell.range)) return;
            [self.window makeFirstResponder:self];
            if (![self runTable:item.tag argument:input.stringValue]) NSBeep();
        }];
        return;
    }
    if (![self runTable:item.tag argument:nil]) NSBeep();
}
- (NSMenu *)cellMenuAt:(NSUInteger)at {
    JMDCellInfo *cell = cellAt(self,at,YES);
    if (!cell) return nil;
    NSMenu *menu = [[NSMenu alloc] initWithTitle:@"表格"];
    if (enabled(self)) {
        for (NSInteger action=JMDViewTable; action<=JMDClearCell; action++) {
            if ((action == JMDOpenAddress && (cell.kind != 4 || !cell.text.length)) ||
                (action != JMDViewTable && !cell.target.row)) continue;
            NSString *title = action == JMDViewTable ? @"临时排序与筛选…" :
                action == JMDOpenAddress ? @"在浏览器中打开网址" : @"清空单元格";
            NSMenuItem *item = [menu addItemWithTitle:title action:@selector(cellCommand:) keyEquivalent:@""];
            item.target = self;
            item.tag = action;
            item.representedObject = cell;
        }
        [menu addItem:NSMenuItem.separatorItem];
    }
    NSArray *names = @[@"", @"编辑单元格", @"", @"", @"", @"下方插入行", @"删除行", @"右侧插入列", @"删除列",
        @"上移行", @"下移行", @"左移列", @"右移列", @"左对齐", @"居中", @"右对齐", @"自动对齐",
        @"设置列宽…", @"文本", @"单选", @"多选", @"日期", @"网址", @"标签选项…", @"升序写入文档", @"降序写入文档"];
    NSInteger limit = enabled(self) ? JMDSortDescending : JMDAlignAuto;
    for (NSInteger action=1; action<=limit; ++action) {
        if (![names[action] length]) continue;
        if (action == JMDInsertRow || action == JMDMoveRowUp || action == JMDAlignLeft ||
            action == JMDColumnWidth || action == JMDSortAscending) [menu addItem:NSMenuItem.separatorItem];
        NSMenuItem *item = [menu addItemWithTitle:names[action] action:@selector(cellCommand:) keyEquivalent:@""];
        item.target = self;
        item.tag = action;
        item.representedObject = cell;
        if (action >= JMDColumnText && action <= JMDColumnURL) item.state = (action-JMDColumnText == cell.kind);
    }
    return menu;
}
@end

// The source editor never inserts hover placeholders in NSTextStorage.
// Only the currently visible field has controls, anchored to its glyphs.
@interface JMDTableHover : NSObject
@property(nonatomic) JMDCellInfo *cell;
@property(nonatomic) NSRect box, move, resize, menu, addRow, addColumn, link, guide;
@property(nonatomic) NSUInteger requested, width;
@end
@implementation JMDTableHover
@end

static NSRect tableRect(JMDTextView *view, JMDSpan span) {
    NSRect screen = [view firstRectForCharacterRange:NSMakeRange(span.start,span.length) actualRange:NULL];
    return [view convertRect:[view.window convertRectFromScreen:screen] fromView:nil];
}

static void paintButton(NSRect frame, NSString *title, JMDStyle *style) {
    if (NSIsEmptyRect(frame)) return;
    NSBezierPath *box = [NSBezierPath bezierPathWithRoundedRect:frame xRadius:4 yRadius:4];
    [style.chrome setFill];
    [box fill];
    [style.separator setStroke];
    [box stroke];
    NSDictionary *attributes = @{ NSFontAttributeName:[NSFont systemFontOfSize:12 weight:NSFontWeightMedium],
                                  NSForegroundColorAttributeName:style.accent };
    NSSize size = [title sizeWithAttributes:attributes];
    [title drawAtPoint:NSMakePoint(round(NSMidX(frame)-size.width/2),round(NSMidY(frame)-size.height/2))
        withAttributes:attributes];
}

@implementation JMDTextView (TableHover)
- (void)clearTableHover {
    JMDTableHover *hover = self.tableHover;
    if (!hover) return;
    [self.tableTasks cancelAllOperations];
    self.tableHover = nil;
    if (hover.cell) self.needsDisplay = YES;
}
- (void)showTableHover:(JMDTableHover *)hover cell:(JMDCellInfo *)cell {
    if (!cell || !self.window || !enabled(self) || self.cellEditor || !self.instantLayout || self.hasMarkedText) return;
    JMDCellTarget target = cell.target;
    NSRect field = tableRect(self,target.field);
    if (!NSIntersectsRect(field,self.visibleRect)) return;
    NSPoint cursor = [self convertPoint:self.window.mouseLocationOutsideOfEventStream fromView:nil];
    if (!NSPointInRect(cursor,NSInsetRect(field,-8,-4))) return;
    hover.cell = cell;
    hover.box = field;
    CGFloat y = NSMinY(field)-17;
    CGFloat x = MIN(NSMaxX(self.visibleRect)-42, MAX(NSMinX(field),NSMinX(self.visibleRect)+2));
    if (!target.row) {
        hover.move = NSMakeRect(x,y,20,16);
        hover.menu = NSMakeRect(x+21,y,18,16);
        hover.resize = NSMakeRect(NSMaxX(field)-3,NSMinY(field),7,NSHeight(field));
    } else {
        NSRect start = tableRect(self,(JMDSpan){target.rowRange.start,0});
        if (NSIntersectsRect(NSInsetRect(start,-1,-1),self.visibleRect))
            hover.move = NSMakeRect(MAX(NSMinX(self.visibleRect)+1,NSMinX(start)-19),NSMidY(start)-10,16,20);
        if (cell.kind == 4 && cell.text.length) hover.link = NSMakeRect(x,y,20,16);
    }
    if (target.row+1 == target.rows)
        hover.addRow = NSMakeRect(NSMidX(field)-13,NSMaxY(field)+2,26,15);
    if (target.column+1 == target.columns)
        hover.addColumn = NSMakeRect(NSMaxX(field)+6,NSMidY(field)-11,16,22);
    self.needsDisplay = YES;
}
- (void)trackTableAt:(NSPoint)point {
    if (self.hasMarkedText || self.cellEditor || !enabled(self) || self.window.attachedSheet) {
        [self clearTableHover];
        return;
    }
    JMDTableHover *old = self.tableHover;
    if (old.cell && (NSPointInRect(point,old.box) || NSPointInRect(point,NSInsetRect(old.move,-4,-4)) ||
        NSPointInRect(point,NSInsetRect(old.menu,-3,-4)) || NSPointInRect(point,old.resize) ||
        NSPointInRect(point,NSInsetRect(old.addRow,-4,-4)) || NSPointInRect(point,NSInsetRect(old.addColumn,-6,-4)) ||
        NSPointInRect(point,NSInsetRect(old.link,-4,-4)))) return;
    NSUInteger index = [self characterAtPoint:point];
    if (old && !old.cell && old.requested == index) return;
    [self clearTableHover];
    if (!possibleCell(self,index)) return;
    JMDTableHover *hover = [JMDTableHover new];
    hover.requested = index;
    self.tableHover = hover;
    // Avoid a document scan on every mouse move. A newer hover, tab change,
    // IME composition or edit discards the old work before it can be drawn.
    __weak JMDTextView *weak = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,90*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
        JMDTextView *view = weak;
        if (view.tableHover != hover) return;
        if (!view.tableTasks) {
            view.tableTasks = [NSOperationQueue new];
            view.tableTasks.maxConcurrentOperationCount = 1;
            view.tableTasks.qualityOfService = NSQualityOfServiceUserInitiated;
        }
        NSString *source = view.string.copy;
        [view.tableTasks addOperationWithBlock:^{
            JMDCellInfo *cell = readCellAt(source,index,YES);
            dispatch_async(dispatch_get_main_queue(),^{
                if (weak.tableHover == hover) [weak showTableHover:hover cell:cell];
            });
        }];
    });
}
- (void)drawTableHover {
    JMDTableHover *hover = self.tableHover;
    if (!hover.cell || self.hasMarkedText) return;
    JMDStyle *style = [(JMDReader *)self.delegate style];
    paintButton(hover.move,@"⠿",style);
    paintButton(hover.menu,@"⋯",style);
    paintButton(hover.link,@"↗",style);
    paintButton(hover.addColumn,@"+",style);
    paintButton(hover.addRow,@"+",style);
    [[style.accent colorWithAlphaComponent:.7] setFill];
    if (!NSIsEmptyRect(hover.resize)) NSRectFill(NSInsetRect(hover.resize,2.5,0));
    if (!NSIsEmptyRect(hover.guide)) NSRectFill(hover.guide);
    if (hover.width)
        paintButton(NSMakeRect(NSMidX(hover.guide)-19,NSMinY(hover.guide)-19,38,18),@(hover.width).stringValue,style);
}
- (BOOL)handleTableHover:(NSEvent *)event {
    JMDTableHover *hover = self.tableHover;
    if (!hover.cell || !self.instantLayout || !enabled(self) || self.hasMarkedText || self.window.attachedSheet) return NO;
    NSPoint point = [self convertPoint:event.locationInWindow fromView:nil];
    BOOL resizing = NSPointInRect(point,hover.resize), moving = NSPointInRect(point,hover.move);
    JMDCellInfo *cell = hover.cell;
    if (NSPointInRect(point,hover.menu)) {
        [self clearTableHover];
        [[self cellMenuAt:cell.range.location] popUpMenuPositioningItem:nil atLocation:point inView:self];
        return YES;
    }
    if (NSPointInRect(point,hover.link)) {
        [self clearTableHover];
        if (!JMDOpenTableAddress(cell.text)) NSBeep();
        return YES;
    }
    JMDTableAction action;
    NSString *argument = nil;
    if (NSPointInRect(point,hover.addColumn)) action = JMDInsertColumn;
    else if (NSPointInRect(point,hover.addRow)) action = JMDInsertRow;
    else if (resizing && event.clickCount == 2) action = JMDColumnWidth;
    else if (resizing || moving) {
        BOOL row = !resizing && cell.target.row;
        NSUInteger width = cell.width ?: (NSUInteger)MAX(72,NSWidth(hover.box)+24);
        NSEventMask mask = NSEventMaskLeftMouseDragged | NSEventMaskLeftMouseUp | NSEventMaskKeyDown;
        while (self.tableHover == hover && self.window.keyWindow) {
            NSEvent *drag = [self.window nextEventMatchingMask:mask untilDate:[NSDate dateWithTimeIntervalSinceNow:.2]
                inMode:NSEventTrackingRunLoopMode dequeue:YES];
            if (!drag) {
                if (!(NSEvent.pressedMouseButtons & 1)) break;
                continue;
            }
            if (drag.type == NSEventTypeKeyDown) {
                if (drag.keyCode == 53) break;
                continue;
            }
            NSPoint current = [self convertPoint:drag.locationInWindow fromView:nil];
            if (drag.type == NSEventTypeLeftMouseUp) {
                if (NSIsEmptyRect(hover.guide) || !NSPointInRect(current,self.visibleRect)) break;
                if (resizing) argument = @(hover.width).stringValue;
                else {
                    if (row) current.x = self.textContainerOrigin.x+6;
                    else current.y = NSMidY(hover.box);
                    JMDCellInfo *target = cellAt(self,[self characterAtPoint:current],NO);
                    if (!target || target.target.table != cell.target.table) break;
                    NSUInteger to = row ? target.target.row : target.target.column;
                    if ((row && !to) || to == (row ? cell.target.row : cell.target.column)) break;
                    argument = @(to).stringValue;
                }
                break;
            }
            if (resizing) hover.width = (NSUInteger)round(MAX(72,MIN(560,width+current.x-point.x)));
            hover.guide = row ? NSMakeRect(self.textContainerOrigin.x,current.y,self.textContainer.containerSize.width,2)
                              : NSMakeRect(current.x,NSMinY(hover.box),2,NSHeight(hover.box));
            self.needsDisplay = YES;
        }
        if (!argument || self.tableHover != hover) { [self clearTableHover]; return YES; }
        action = resizing ? JMDColumnWidth : row ? JMDMoveRowTo : JMDMoveColumnTo;
    } else return NO;
    [self clearTableHover];
    [self.window makeFirstResponder:self];
    self.selectedRange = cell.range;
    if (![self runTable:action argument:argument]) NSBeep();
    return YES;
}
@end
