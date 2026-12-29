#import "Chrome.h"
#import "Reader.h"
#import "Core.h"

@implementation JMDWindow
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    // Dispatch ⌘B before AppKit looks up the legacy sidebar accelerator.
    // Search fields and other controls retain their own key equivalents.
    if ([self.delegate isKindOfClass:JMDReader.class]) {
        JMDReader *reader = (JMDReader *)self.delegate;
        NSUInteger keys = event.modifierFlags & (NSEventModifierFlagCommand | NSEventModifierFlagShift |
            NSEventModifierFlagControl | NSEventModifierFlagOption);
        if (reader.showingSource && self.firstResponder == reader.text &&
            [event.charactersIgnoringModifiers.lowercaseString isEqual:@"b"]) {
            if (keys == NSEventModifierFlagCommand) {
                if (reader.canFormat && !event.isARepeat) [reader.text runFormat:JMDFmtBold];
                return YES;
            }
            if (keys == (NSEventModifierFlagCommand | NSEventModifierFlagOption)) {
                if (reader.canFormat && !event.isARepeat) [reader toggleTree:self];
                return YES;
            }
        }
    }
    return [super performKeyEquivalent:event];
}
- (void)sendEvent:(NSEvent *)event {
    if (event.type == NSEventTypeKeyDown && event.keyCode == 53 &&
        !([self.firstResponder isKindOfClass:NSTextView.class] && [(NSTextView *)self.firstResponder hasMarkedText]) &&
        self.onEscape && self.onEscape()) return;
    [super sendEvent:event];
}
- (NSArray<NSURL *> *)files:(id<NSDraggingInfo>)info {
    NSArray *urls = [info.draggingPasteboard readObjectsForClasses:@[NSURL.class]
        options:@{NSPasteboardURLReadingFileURLsOnlyKey:@YES}];
    NSMutableArray *files = [NSMutableArray array];
    for (NSURL *url in urls) {
        if ([@[@"md", @"markdown"] containsObject:url.pathExtension.lowercaseString]) [files addObject:url];
    }
    return files;
}
- (NSDragOperation)draggingEntered:(id<NSDraggingInfo>)sender {
    BOOL canOpen = [self files:sender].count > 0;
    if (self.onDragFeedback) self.onDragFeedback(canOpen);
    return canOpen ? NSDragOperationCopy : NSDragOperationNone;
}
- (void)draggingExited:(id<NSDraggingInfo>)sender { if (self.onDragFeedback) self.onDragFeedback(NO); }
- (void)draggingEnded:(id<NSDraggingInfo>)sender { [self draggingExited:sender]; }
- (BOOL)performDragOperation:(id<NSDraggingInfo>)sender {
    [self draggingExited:sender];
    NSArray *files = [self files:sender];
    if (!files.count || !self.onFiles) return NO;
    self.onFiles(files);
    return YES;
}
@end

@implementation JMDDropOverlay
- (NSView *)hitTest:(NSPoint)point { return nil; }
- (void)drawRect:(NSRect)rect {
    NSRect box = NSInsetRect(self.bounds,NSWidth(self.bounds)*.18,NSHeight(self.bounds)*.18);
    NSBezierPath *clip = [NSBezierPath bezierPathWithRoundedRect:box xRadius:16 yRadius:16];
    [clip addClip];
    [[_ink colorWithAlphaComponent:.045] setFill];
    NSRectFillUsingOperation(box,NSCompositingOperationSourceOver);
    NSBezierPath *stripes = NSBezierPath.bezierPath;
    for (CGFloat x=NSMinX(box)-NSHeight(box);x<NSMaxX(box);x+=18) {
        [stripes moveToPoint:NSMakePoint(x,NSMinY(box))];
        [stripes relativeLineToPoint:NSMakePoint(NSHeight(box),NSHeight(box))];
    }
    stripes.lineWidth = 6;
    [[_ink colorWithAlphaComponent:.10] setStroke];
    [stripes stroke];
}
@end

@interface JMDButton : NSButton
@property(nonatomic) BOOL hovered, selected;
@property(nonatomic, strong) JMDStyle *style;
@end

@implementation JMDButton {
    NSTrackingArea *_area;
}
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (_area) [self removeTrackingArea:_area];
    _area = [[NSTrackingArea alloc] initWithRect:NSZeroRect options:NSTrackingInVisibleRect |
        NSTrackingActiveInKeyWindow | NSTrackingMouseEnteredAndExited owner:self userInfo:nil];
    [self addTrackingArea:_area];
}
- (void)mouseEntered:(NSEvent *)event { self.hovered = YES; self.needsDisplay = YES; }
- (void)mouseExited:(NSEvent *)event { self.hovered = NO; self.needsDisplay = YES; }
- (void)drawRect:(NSRect)rect {
    BOOL active = self.selected || self.hovered || self.highlighted;
    if (active) {
        NSColor *fill = self.selected && self.tag >= JMDRead && self.tag <= JMDSource
            ? self.style.background : [self.style.accent colorWithAlphaComponent:self.highlighted ? .2 : .10];
        [fill setFill];
        [[NSBezierPath bezierPathWithRoundedRect:NSInsetRect(self.bounds, 1, 1) xRadius:6 yRadius:6] fill];
    }
    [self.cell drawInteriorWithFrame:self.bounds inView:self];
}
@end

// One set of controls is reused in both positions. The overflow menu always
// includes all commands, including labels for narrow-window and VoiceOver use.
@implementation JMDFormatBar {
    NSMutableArray<JMDButton *> *_tools;
    JMDButton *_switcher, *_more;
    JMDStyle *_style;
    BOOL _pinned;
}
- (JMDButton *)add:(NSInteger)tag symbol:(NSString *)symbol fallback:(NSString *)title hint:(NSString *)hint {
    JMDButton *button = [[JMDButton alloc] initWithFrame:NSZeroRect];
    button.bordered = NO;
    button.bezelStyle = NSBezelStyleRegularSquare;
    button.refusesFirstResponder = YES;
    button.image = symbol ? [NSImage imageWithSystemSymbolName:symbol accessibilityDescription:hint] : nil;
    if (button.image) button.imagePosition = NSImageOnly;
    button.title = button.image ? @"" : title;
    button.font = [NSFont systemFontOfSize:12 weight:NSFontWeightMedium];
    button.toolTip = hint;
    [button setAccessibilityLabel:hint];
    button.target = self;
    button.action = @selector(pressed:);
    button.tag = tag;
    [self addSubview:button];
    return button;
}
- (instancetype)initWithFrame:(NSRect)frame {
    if ((self = [super initWithFrame:frame])) {
        self.wantsLayer = YES;
        _tools = [NSMutableArray array];
        NSArray *items = @[
            @[@(JMDFmtTheme),@"paintpalette",@"色"], @[@(JMDFmtSize),@"",@"16"],
            @[@(JMDFmtH1),@"",@"H1"], @[@(JMDFmtH2),@"",@"H2"], @[@(JMDFmtH3),@"",@"H3"],
            @[@(JMDFmtFence),@"chevron.left.forwardslash.chevron.right",@"{ }"],
            @[@(JMDFmtCode),@"chevron.left.slash.chevron.right",@"</>"],
            @[@(JMDFmtImage),@"photo",@"图"], @[@(JMDFmtEmoji),@"face.smiling",@"☺"],
            @[@(JMDFmtBold),@"bold",@"B"], @[@(JMDFmtItalic),@"italic",@"I"],
            @[@(JMDFmtStrike),@"strikethrough",@"S"], @[@(JMDFmtHighlight),@"highlighter",@"亮"],
            @[@(JMDFmtLink),@"link",@"链"], @[@(JMDFmtQuote),@"text.quote",@"“"],
            @[@(JMDFmtBullet),@"list.bullet",@"•"], @[@(JMDFmtOrdered),@"list.number",@"1."],
            @[@(JMDFmtTask),@"checklist",@"☑"], @[@(JMDFmtRule),@"minus",@"—"],
            @[@(JMDFmtMermaid),@"point.3.connected.trianglepath.dotted",@"◇"],
            @[@(JMDFmtTable),@"tablecells",@"表"],
        ];
        for (NSArray *item in items) {
            JMDFormat cmd = [item[0] integerValue];
            [_tools addObject:[self add:cmd symbol:[item[1] length] ? item[1] : nil
                               fallback:item[2] hint:JMDFormatName(cmd)]];
        }
        _more = [self add:-1 symbol:@"ellipsis" fallback:@"…" hint:@"全部格式"];
        _switcher = [self add:-2 symbol:@"pin" fallback:@"↥" hint:@"固定到顶部"];
        _switcher.alphaValue = .48;
    }
    return self;
}
- (NSButton *)button:(JMDFormat)command {
    for (NSButton *button in _tools) if (button.tag == command) return button;
    return nil;
}
- (void)pressed:(NSButton *)sender {
    if (![self.reader.text finishCell:YES] || !self.reader.canFormat) return;
    if (sender == _more) {
        NSMenu *menu = [NSMenu new];
        JMDAddFormatItems(menu,self.reader);
        [menu popUpMenuPositioningItem:nil atLocation:NSMakePoint(0,_pinned ? -4 : NSHeight(sender.bounds)+4)
                                  inView:sender];
    } else if (sender == _switcher) {
        [self.reader chooseToolbar:sender];
    } else [self.reader formatMarkdown:sender];
}
- (void)updateStyle:(JMDStyle *)style pinned:(BOOL)pinned {
    _style = style;
    _pinned = pinned;
    self.layer.backgroundColor = style.chrome.CGColor;
    self.layer.cornerRadius = pinned ? 0 : 17;
    self.layer.borderWidth = pinned ? 0 : .5;
    self.layer.borderColor = style.separator.CGColor;
    _switcher.tag = pinned ? JMDToolbarFloat : JMDToolbarTop;
    _switcher.toolTip = self.reader.focused ? @"隐藏工具栏" : pinned ? @"切换为底部浮动工具栏" : @"固定到顶部";
    [_switcher setAccessibilityLabel:_switcher.toolTip];
    NSString *symbol = self.reader.focused ? @"xmark" : pinned ? @"pin.slash" : @"pin";
    _switcher.image = [NSImage imageWithSystemSymbolName:symbol accessibilityDescription:_switcher.toolTip];
    [self button:JMDFmtSize].title = [NSString stringWithFormat:@"%ld",style.fontSize];
    for (JMDButton *button in self.subviews) {
        button.style = style;
        button.contentTintColor = style.foreground;
        if (button.title.length) button.attributedTitle = [[NSAttributedString alloc] initWithString:button.title
            attributes:@{NSForegroundColorAttributeName:style.foreground, NSFontAttributeName:button.font}];
        button.needsDisplay = YES;
    }
    self.needsLayout = YES;
    [self refreshSelection];
}
- (void)refreshSelection {
    JMDTextView *text = self.reader.text;
    if (self.hidden || !text.editable || text.hasMarkedText || NSMaxRange(text.selectedRange)>text.string.length) return;
    NSRange selected = text.selectedRange;
    uint32_t state = 0;
    if (selected.length <= 8192) {
        NSRange lines = [text.string lineRangeForRange:selected];
        if (lines.length <= 8192) {
            NSData *utf8 = [[text.string substringWithRange:lines] dataUsingEncoding:NSUTF8StringEncoding];
            state = jmd_inline_state((JMDBytes){utf8.bytes,utf8.length},
                (JMDSpan){selected.location-lines.location,selected.length});
        }
    }
    for (JMDButton *button in _tools) {
        if (button.tag < JMDFmtBold || button.tag > JMDFmtCode) continue;
        button.selected = (state & (1u << button.tag)) != 0;
        button.contentTintColor = button.selected ? _style.accent : _style.foreground;
        [button setAccessibilityValue:@(button.selected)];
        button.needsDisplay = YES;
    }
}
- (void)layout {
    [super layout];
    CGFloat x = 8, y = floor((NSHeight(self.bounds)-24)/2), end = NSWidth(self.bounds)-32;
    CGFloat needed = (_tools.count-(_pinned ? 0 : 2))*26;
    _more.hidden = needed <= end-x;
    _switcher.frame = NSMakeRect(end,y,24,24);
    if (!_more.hidden) {
        end -= 26;
        _more.frame = NSMakeRect(end,y,24,24);
    }
    for (JMDButton *button in _tools) {
        BOOL appearance = button.tag == JMDFmtTheme || button.tag == JMDFmtSize;
        button.hidden = (appearance && !_pinned) || x+24 > end;
        if (button.hidden) continue;
        button.frame = NSMakeRect(x,y,24,24);
        x += 26;
    }
}
@end

@implementation JMDHeader {
    NSMutableArray<JMDButton *> *_buttons;
    NSTextField *_status;
    NSString *_saveLabel;
    BOOL _dirty, _saving;
    NSView *_mode;
    JMDButton *_leave;
    JMDStyle *_style;
    NSArray<NSURL *> *_tabs;
    NSIndexSet *_dirtyTabs, *_untitledTabs;
    NSUInteger _currentTab;
    NSButton *_switcher;
    NSMutableArray<NSView *> *_chips;
}
- (JMDButton *)add:(NSString *)symbol title:(NSString *)title hint:(NSString *)hint parent:(NSView *)parent {
    JMDButton *b = [[JMDButton alloc] initWithFrame:NSZeroRect];
    b.bordered = NO;
    b.bezelStyle = NSBezelStyleRegularSquare;
    b.title = title ?: @"";
    b.toolTip = hint ?: title;
    [b setAccessibilityLabel:hint ?: title];
    b.target = self;
    b.action = @selector(pressed:);
    b.tag = _buttons.count;
    if (symbol) {
        b.image = [NSImage imageWithSystemSymbolName:symbol accessibilityDescription:hint];
        b.imagePosition = NSImageOnly;
    }
    [_buttons addObject:b];
    [parent addSubview:b];
    return b;
}
- (instancetype)initWithFrame:(NSRect)frame {
    if ((self = [super initWithFrame:frame])) {
        self.wantsLayer = YES;
        _buttons = [NSMutableArray array];
        _mode = [NSView new];
        _mode.wantsLayer = YES;
        _mode.layer.cornerRadius = 7;
        [self addSubview:_mode];
        _exitPill = [[NSView alloc] initWithFrame:NSMakeRect(0,0,54,28)];
        _exitPill.wantsLayer = YES;
        _exitPill.layer.cornerRadius = 14;
        _exitPill.layer.borderWidth = 1;
        [self add:@"sidebar.left" title:nil hint:@"文档树" parent:self];
        for (NSString *title in @[@"文件", @"视图", @"设置", @"关于"]) {
            [self add:nil title:title hint:nil parent:self];
        }
        [self add:@"viewfinder" title:nil hint:@"专注模式" parent:self];
        [self add:@"eye" title:nil hint:@"预览" parent:_mode];
        [self add:@"pencil" title:nil hint:@"即时编辑  ⇧⌘E" parent:_mode];
        [self add:@"chevron.left.forwardslash.chevron.right" title:nil hint:@"源码编辑" parent:_mode];
        [self add:@"ellipsis" title:nil hint:@"更多阅读选项" parent:self];
        [self add:@"magnifyingglass" title:nil hint:@"查找  ⌘F" parent:self];
        [self add:@"chevron.down" title:nil hint:@"专注选项" parent:_exitPill].frame = NSMakeRect(27,1,25,26);
        _leave = [self add:@"arrow.down.right.and.arrow.up.left" title:nil hint:@"退出专注  Esc" parent:_exitPill];
        _leave.tag = JMDFocus;
        _leave.frame = NSMakeRect(2,1,26,26);
        _status = [NSTextField labelWithString:@"●  已保存"];
        _status.font = [NSFont systemFontOfSize:12];
        _filename = [NSTextField labelWithString:@""];
        _filename.font = [NSFont systemFontOfSize:13];
        _filename.lineBreakMode = NSLineBreakByTruncatingMiddle;
        [self addSubview:_filename];
        [self addSubview:_status];
        _switcher = [NSButton buttonWithTitle:@"" target:self action:@selector(switcher:)];
        _switcher.bordered = NO;
        _switcher.hidden = YES;
        _switcher.font = [NSFont systemFontOfSize:12];
        [self addSubview:_switcher];
        _chips = [NSMutableArray array];
    }
    return self;
}
- (BOOL)mouseDownCanMoveWindow { return YES; }
- (void)mouseDown:(NSEvent *)event {
    if (event.clickCount == 2) [self.window performZoom:nil];
    else [self.window performWindowDragWithEvent:event];
}
- (void)pressed:(NSButton *)sender {
    if (self.onCommand) self.onCommand(sender);
}
- (NSButton *)button:(JMDCommand)command { return _buttons[command]; }
- (void)setHome:(BOOL)home {
    if (_home == home) return;
    _home = home;
    self.needsLayout = YES;
}
- (void)styleSaveLabel {
    if (!_saveLabel) return;
    NSColor *dot = _dirty ? NSColor.systemOrangeColor : NSColor.systemGreenColor;
    if ([_saveLabel containsString:@"失败"]) dot = NSColor.systemRedColor;
    else if ([_saveLabel containsString:@"暂停"]) dot = NSColor.systemOrangeColor;
    else if (_saving || [_saveLabel containsString:@"缓存"] || [_saveLabel isEqual:@"未命名"])
        dot = _style.accent ?: NSColor.controlAccentColor;
    NSMutableAttributedString *text = [[NSMutableAttributedString alloc] initWithString:[@"●  " stringByAppendingString:_saveLabel]
        attributes:@{NSFontAttributeName:_status.font, NSForegroundColorAttributeName:_style.secondary ?: NSColor.secondaryLabelColor}];
    [text addAttributes:@{NSForegroundColorAttributeName:dot, NSFontAttributeName:[NSFont systemFontOfSize:9],
        NSBaselineOffsetAttributeName:@1} range:NSMakeRange(0,1)];
    _status.attributedStringValue = text;
    self.needsLayout = YES;
}
- (void)setSaveLabel:(NSString *)label hint:(NSString *)hint {
    if (!label.length) label = _saving ? @"保存中…" : _dirty ? @"未保存" : @"已保存";
    if (!hint.length) hint = _saving ? @"正在写入文件" :
        _dirty ? @"当前文档有未保存的更改，按 ⌘S 保存" : @"当前文档没有未保存的更改";
    if (![_status.toolTip isEqual:hint]) {
        _status.toolTip = hint;
        [_status setAccessibilityHelp:hint];
    }
    if ([_saveLabel isEqual:label]) return;
    _saveLabel = label.copy;
    [_status setAccessibilityLabel:label];
    [self styleSaveLabel];
}
- (void)setDirtyTabs:(NSIndexSet *)indexes saving:(BOOL)saving dirty:(BOOL)dirty {
    if (_saving != saving || _dirty != dirty || !_saveLabel) {
        _saving = saving;
        _dirty = dirty;
        [self setSaveLabel:nil hint:nil];
    }
    if (_tabs.count) _switcher.title = [NSString stringWithFormat:@"%@%lu ▾",dirty ? @"● " : @"",_tabs.count];
    if ([_dirtyTabs isEqual:indexes]) return;
    _dirtyTabs = indexes.copy;
    for (NSUInteger i=0; i<_chips.count; i++) {
        NSButton *tab = _chips[i].subviews.firstObject;
        tab.title = [_dirtyTabs containsIndex:i] ? [@"● " stringByAppendingString:_tabs[i].lastPathComponent] :
            _tabs[i].lastPathComponent;
    }
}
- (void)setTabs:(NSArray<NSURL *> *)urls current:(NSUInteger)index {
    _currentTab = index;
    if (index < urls.count) {
        _switcher.title = [NSString stringWithFormat:@"%lu ▾",urls.count];
        _switcher.toolTip = [NSString stringWithFormat:@"打开的文档 · %@", urls[index].lastPathComponent];
        [_switcher setAccessibilityLabel:_switcher.toolTip];
    }
    self.needsLayout = YES;
    if ([_tabs isEqualToArray:urls]) return;
    _tabs = urls.copy;
    _dirtyTabs = nil;
    _untitledTabs = nil;
    for (NSView *chip in _chips) [chip removeFromSuperview];
    [_chips removeAllObjects];
    for (NSUInteger i=0;i<_tabs.count;i++) {
        NSView *chip = [NSView new];
        chip.wantsLayer = YES;
        chip.layer.cornerRadius = 5;
        chip.layer.borderWidth = 1;
        NSURL *url = _tabs[i];
        JMDButton *tab = [JMDButton new];
        tab.title = url.lastPathComponent;
        tab.target = self;
        tab.action = @selector(selectTab:);
        tab.bezelStyle = NSBezelStyleRegularSquare;
        tab.lineBreakMode = NSLineBreakByTruncatingMiddle;
        tab.font = [NSFont systemFontOfSize:12];
        tab.toolTip = url.path;
        tab.alignment = NSTextAlignmentLeft;
        tab.bordered = NO;
        tab.tag = i;
        NSString *label = [@"关闭 " stringByAppendingString:url.lastPathComponent];
        JMDButton *close = [JMDButton new];
        close.image = [NSImage imageWithSystemSymbolName:@"xmark" accessibilityDescription:label];
        close.imagePosition = NSImageOnly;
        close.bezelStyle = NSBezelStyleRegularSquare;
        close.target = self;
        close.action = @selector(closeTab:);
        close.bordered = NO;
        close.imageScaling = NSImageScaleProportionallyDown;
        close.toolTip = label;
        close.tag = i;
        [chip addSubview:tab];
        [chip addSubview:close];
        [self addSubview:chip];
        [_chips addObject:chip];
    }
}
- (NSString *)tabHint:(NSUInteger)index {
    return [_untitledTabs containsIndex:index] ? @"按 ⌘S 选择保存位置" : _tabs[index].path;
}
- (void)setUntitledTabs:(NSIndexSet *)indexes {
    if ([_untitledTabs isEqual:indexes]) return;
    _untitledTabs = indexes.copy;
    for (NSUInteger i=0; i<_chips.count; ++i) _chips[i].subviews.firstObject.toolTip = [self tabHint:i];
}
- (void)selectTab:(id)sender { if (_onSelectTab) _onSelectTab([sender tag]); }
- (void)closeTab:(id)sender { if (_onCloseTab) _onCloseTab([sender tag]); }
- (void)switcher:(NSButton *)sender {
    NSMenu *menu = [NSMenu new];
    NSCountedSet *names = [[NSCountedSet alloc] initWithArray:[_tabs valueForKey:@"lastPathComponent"]];
    for (NSUInteger i=0;i<_tabs.count;i++) {
        NSString *name = _tabs[i].lastPathComponent;
        if ([names countForObject:name] > 1 && ![_untitledTabs containsIndex:i])
            name = _tabs[i].path.stringByAbbreviatingWithTildeInPath;
        if ([_dirtyTabs containsIndex:i]) name = [@"● " stringByAppendingString:name];
        NSMenuItem *entry = [menu addItemWithTitle:name action:@selector(selectTab:) keyEquivalent:@""];
        entry.tag = i;
        entry.state = i == _currentTab;
        entry.target = self;
        entry.toolTip = [self tabHint:i];
    }
    [menu addItem:NSMenuItem.separatorItem];
    NSMenuItem *close = [menu addItemWithTitle:@"关闭当前标签" action:@selector(closeTab:) keyEquivalent:@"w"];
    close.tag = _currentTab;
    close.target = self;
    [menu popUpMenuPositioningItem:nil atLocation:NSMakePoint(0,-4) inView:sender];
}
- (void)layoutTabs:(NSRect)bounds {
    BOOL tabs = _tabs.count && !_home;
    _switcher.hidden = !tabs;
    _filename.hidden = _home || tabs;
    if (tabs) {
        _switcher.frame = NSMakeRect(NSMaxX(bounds)-38,NSMinY(bounds),38,26);
        _switcher.contentTintColor = _style.secondary;
    }
    // Always keep the active tab in the visible run. In compact windows
    // the switcher also serves as the full document list.
    CGFloat room = NSWidth(bounds)-42;
    NSUInteger count = tabs ? MIN(_tabs.count,(NSUInteger)MAX(0,floor(room/100))) : 0;
    NSUInteger start = _currentTab < count ? 0 : _currentTab+1-count;
    CGFloat width = count ? MIN(148,floor((room+5)/count)-5) : 0;
    for (NSUInteger i=0;i<_chips.count;i++) {
        NSView *chip = _chips[i];
        chip.hidden = !count || i < start || i >= start+count;
        if (chip.hidden) continue;
        chip.frame = NSMakeRect(NSMinX(bounds)+(i-start)*(width+5),NSMinY(bounds),width,25);
        BOOL active = i == _currentTab;
        chip.layer.borderColor = (active ? [_style.accent colorWithAlphaComponent:.36] : _style.separator).CGColor;
        chip.layer.backgroundColor = (active ? _style.background : _style.chrome).CGColor;
        JMDButton *tab = (JMDButton *)chip.subviews.firstObject, *close = (JMDButton *)chip.subviews.lastObject;
        tab.style = close.style = _style;
        tab.contentTintColor = active ? _style.foreground : _style.secondary;
        close.contentTintColor = _style.secondary;
        tab.frame = NSMakeRect(7,0,width-30,25);
        close.frame = NSMakeRect(width-21,3,18,18);
        [tab setAccessibilityValue:@(active)];
    }
}
- (void)updateStyle:(JMDStyle *)style source:(BOOL)source focused:(BOOL)focus tree:(BOOL)tree {
    _style = style;
    self.needsLayout = YES;
    self.layer.backgroundColor = style.background.CGColor;
    _mode.layer.backgroundColor = style.separator.CGColor;
    _filename.textColor = style.secondary;
    [self styleSaveLabel];
    _exitPill.layer.backgroundColor = [style.chrome colorWithAlphaComponent:.92].CGColor;
    _exitPill.layer.borderColor = style.separator.CGColor;
    JMDCommand mode = !source ? JMDRead : _instant ? JMDInstant : JMDSource;
    for (JMDButton *b in _buttons) {
        b.style = style;
        b.selected = (b.tag == JMDTree && tree) || (b.tag == JMDFocus && focus && b != _leave)
            || b.tag == mode;
        b.contentTintColor = b.selected ? style.accent : style.secondary;
        if (b.title.length) b.attributedTitle = [[NSAttributedString alloc] initWithString:b.title
            attributes:@{NSFontAttributeName:[NSFont systemFontOfSize:13], NSForegroundColorAttributeName:style.secondary}];
        [b setAccessibilityValue:@(b.selected)];
        b.needsDisplay = YES;
    }
}
- (void)layout {
    [super layout];
    CGFloat w = self.bounds.size.width, y = floor((self.bounds.size.height-28)/2);
    CGFloat x = 80;
    for (NSInteger index = JMDTree; index <= JMDAbout; ++index) {
        JMDButton *button = _buttons[index];
        button.hidden = !_home && ((w < 695 && index == JMDAbout) || (w < 624 && index == JMDPreferences)
            || (w < 540 && index == JMDView));
        if (button.hidden) continue;
        button.frame = NSMakeRect(x, y, index == JMDTree ? 32 : 44, 28);
        x = NSMaxX(button.frame) + 1;
    }
    _buttons[JMDFind].frame = NSMakeRect(w-40,y,30,28);
    _buttons[JMDMore].frame = NSMakeRect(w-72,y,30,28);
    CGFloat segment = w < 540 ? 28 : 33;
    CGFloat modeWidth = segment * 3 + 2;
    _mode.frame = NSMakeRect(NSMinX(_buttons[JMDMore].frame)-4-modeWidth,y,modeWidth,28);
    for (NSInteger i=JMDRead; i<=JMDSource; ++i) {
        _buttons[i].frame = NSMakeRect(1+(i-JMDRead)*segment,1,segment,26);
    }
    _mode.hidden = _buttons[JMDFind].hidden = _buttons[JMDMore].hidden = _home;
    // Keep all three modes reachable even at the 400 pt minimum. Focus
    // remains available in the overflow menu beside the segmented control.
    CGFloat right = NSMinX(_mode.frame);
    _buttons[JMDFocus].hidden = _home || w < 460;
    if (!_buttons[JMDFocus].hidden) {
        right -= 36;
        _buttons[JMDFocus].frame = NSMakeRect(right,y,32,28);
    }
    // Reserve the actual label width before computing the number of tabs.
    // A long pause or failure message must not run under the focus button.
    CGFloat statusWidth = ceil(_status.attributedStringValue.size.width)+6;
    _status.hidden = _home || w < 744;
    _status.frame = NSMakeRect(right-4-statusWidth,y+5,statusWidth,19);
    CGFloat room = MAX(0,right-14-x-(_status.hidden ? 0 : statusWidth+4));
    _filename.frame = NSMakeRect(x+9,y+5,room,19);
    [self layoutTabs:NSMakeRect(x+4,y+1,room+4,25)];
}
@end

@implementation JMDWidthGrip
- (void)resetCursorRects { [self addCursorRect:self.bounds cursor:NSCursor.resizeLeftRightCursor]; }
- (void)mouseDown:(NSEvent *)event {
    if (event.clickCount > 1 && self.onDrag) self.onDrag(event.locationInWindow.x, YES, YES);
}
- (void)mouseDragged:(NSEvent *)event {
    if (self.onDrag) self.onDrag(event.locationInWindow.x, NO, NO);
}
- (void)mouseUp:(NSEvent *)event {
    if (self.onDrag) self.onDrag(event.locationInWindow.x, NO, YES);
}
@end

@implementation JMDCanvas {
    NSTrackingArea *_edge;
}
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (_edge) [self removeTrackingArea:_edge];
    _edge = nil;
    if (!self.focused) return;
    CGFloat height = 43;
    _edge = [[NSTrackingArea alloc] initWithRect:NSMakeRect(0,self.bounds.size.height-height,self.bounds.size.width,height)
        options:NSTrackingActiveInKeyWindow | NSTrackingMouseEnteredAndExited | NSTrackingMouseMoved owner:self userInfo:nil];
    [self addTrackingArea:_edge];
}
- (void)mouseMoved:(NSEvent *)event {
    if (self.focused && event.locationInWindow.y >= NSHeight(self.bounds)-5 && self.onHover) self.onHover(YES);
}
- (void)mouseExited:(NSEvent *)event { if (self.onHover) self.onHover(NO); }
- (void)viewDidChangeEffectiveAppearance {
    [super viewDidChangeEffectiveAppearance];
    if (self.onAppearanceChange) self.onAppearanceChange();
}
@end
