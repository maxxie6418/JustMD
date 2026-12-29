#import "CellPicker.h"

@interface JMDTagPicker : NSObject <NSTableViewDelegate,NSTableViewDataSource,NSSearchFieldDelegate>
@property(nonatomic) BOOL single;
@property(nonatomic) NSMutableOrderedSet<NSString *> *options, *selected;
@property(nonatomic) NSArray<NSString *> *visible;
@property(nonatomic) NSSearchField *search;
@property(nonatomic) NSTableView *grid;
@property(nonatomic, weak) NSButton *apply;
@end

@implementation JMDTagPicker
- (NSString *)query {
    return [self.search.stringValue stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
}
- (void)reload {
    NSString *query = self.query;
    NSMutableArray *matches = [NSMutableArray array];
    for (NSString *name in _options) {
        if (!query.length || [name localizedStandardContainsString:query]) [matches addObject:name];
    }
    if (query.length && ![_options containsObject:query]) [matches addObject:query];
    _visible = matches;
    [_grid reloadData];
}
- (void)controlTextDidChange:(NSNotification *)notification { [self reload]; }
- (BOOL)choose:(NSString *)name {
    if ([name containsString:@","] || [name rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location != NSNotFound) {
        NSBeep();
        return NO;
    }
    if (_single) [_selected removeAllObjects];
    [_selected addObject:name];
    [_options addObject:name];
    _search.stringValue = @"";
    [self reload];
    return YES;
}
- (BOOL)control:(NSControl *)control textView:(NSTextView *)editor doCommandBySelector:(SEL)command {
    if (editor.hasMarkedText || command != @selector(insertNewline:)) return NO;
    if (!self.query.length || ([self choose:self.query] && self.single)) [_apply performClick:nil];
    return YES;
}
- (void)toggle:(NSButton *)sender {
    NSString *name = _visible[sender.tag];
    if ([_selected containsObject:name]) {
        [_selected removeObject:name];
        [self reload];
    } else if ([self choose:name] && _single) [_apply performClick:nil];
}
- (NSInteger)numberOfRowsInTableView:(NSTableView *)table { return _visible.count; }
- (NSView *)tableView:(NSTableView *)table viewForTableColumn:(NSTableColumn *)column row:(NSInteger)row {
    NSString *name = _visible[row];
    NSString *title = [_options containsObject:name] ? name : [NSString stringWithFormat:@"新建“%@”",name];
    NSButton *button = _single ? [NSButton radioButtonWithTitle:title target:self action:@selector(toggle:)]
                               : [NSButton checkboxWithTitle:title target:self action:@selector(toggle:)];
    button.tag = row;
    button.state = [_selected containsObject:name] ? NSControlStateValueOn : NSControlStateValueOff;
    button.toolTip = name;
    return button;
}
- (NSView *)build:(NSString *)text options:(NSString *)options {
    _options = [NSMutableOrderedSet orderedSet];
    for (NSString *option in [options componentsSeparatedByString:@"\n"])
        if (option.length) [_options addObject:option];
    _selected = [NSMutableOrderedSet orderedSet];
    for (NSString *value in [text componentsSeparatedByString:@","]) {
        NSString *name = [value stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
        if (name.length) { [_selected addObject:name]; [_options addObject:name]; }
    }
    NSView *content = [[NSView alloc] initWithFrame:NSMakeRect(0,0,280,206)];
    _search = [[NSSearchField alloc] initWithFrame:NSMakeRect(0,180,280,24)];
    _search.placeholderString = @"搜索或按回车新建标签";
    _search.delegate = self;
    [content addSubview:_search];
    _grid = [NSTableView new];
    _grid.headerView = nil;
    _grid.rowHeight = 24;
    _grid.selectionHighlightStyle = NSTableViewSelectionHighlightStyleNone;
    NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:@"tag"];
    column.width = 260;
    [_grid addTableColumn:column];
    _grid.delegate = self;
    _grid.dataSource = self;
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0,0,280,172)];
    scroll.hasVerticalScroller = YES;
    scroll.documentView = _grid;
    [content addSubview:scroll];
    [self reload];
    return content;
}
@end

void JMDChooseCell(NSWindow *window, NSUInteger kind, NSString *text, NSString *options,
                   void (^commit)(NSString *value)) {
    if (!window || window.attachedSheet || kind < 1 || kind > 3) return;
    NSAlert *sheet = [NSAlert new];
    sheet.messageText = kind == 3 ? @"选择日期" : kind == 2 ? @"多选标签" : @"单选标签";
    NSButton *apply = [sheet addButtonWithTitle:@"应用"];
    [sheet addButtonWithTitle:@"取消"].keyEquivalent = @"\e";
    [sheet addButtonWithTitle:@"清除"];
    if (kind == 3) {
        [sheet addButtonWithTitle:@"今天"];
        NSDateFormatter *format = [NSDateFormatter new];
        format.locale = [NSLocale localeWithLocaleIdentifier:@"en_US_POSIX"];
        format.calendar = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierGregorian];
        format.dateFormat = @"yyyy-MM-dd";
        NSDatePicker *picker = [NSDatePicker new];
        picker.datePickerStyle = NSClockAndCalendarDatePickerStyle;
        picker.datePickerElements = NSYearMonthDayDatePickerElementFlag;
        picker.calendar = format.calendar;
        picker.dateValue = [format dateFromString:text] ?: NSDate.date;
        [picker sizeToFit];
        sheet.accessoryView = picker;
        [sheet beginSheetModalForWindow:window completionHandler:^(NSModalResponse result) {
            if (result == NSAlertFirstButtonReturn) commit([format stringFromDate:picker.dateValue]);
            else if (result == NSAlertThirdButtonReturn) commit(@"");
            else if (result == NSAlertThirdButtonReturn+1) commit([format stringFromDate:NSDate.date]);
        }];
        return;
    }
    JMDTagPicker *picker = [JMDTagPicker new];
    picker.single = kind == 1;
    picker.apply = apply;
    sheet.accessoryView = [picker build:text options:options];
    sheet.window.initialFirstResponder = picker.search;
    [sheet beginSheetModalForWindow:window completionHandler:^(NSModalResponse result) {
        if (result == NSAlertThirdButtonReturn) commit(@"");
        else if (result == NSAlertFirstButtonReturn) commit([picker.selected.array componentsJoinedByString:@", "]);
    }];
}
