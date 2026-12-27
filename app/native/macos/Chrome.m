#import "Chrome.h"

@implementation JMDWindow
- (void)sendEvent:(NSEvent *)event {
    if (event.type == NSEventTypeKeyDown && event.keyCode == 53 && self.onEscape && self.onEscape()) return;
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
        NSColor *fill = self.selected && (self.tag == JMDRead || self.tag == JMDSource)
            ? self.style.background : [self.style.accent colorWithAlphaComponent:self.highlighted ? .2 : .10];
        [fill setFill];
        [[NSBezierPath bezierPathWithRoundedRect:NSInsetRect(self.bounds, 1, 1) xRadius:6 yRadius:6] fill];
    }
    [self.cell drawInteriorWithFrame:self.bounds inView:self];
}
@end

@implementation JMDHeader {
    NSMutableArray<JMDButton *> *_buttons;
    NSTextField *_status;
    NSView *_mode;
    JMDButton *_leave;
    JMDStyle *_style;
    NSArray<NSURL *> *_tabs;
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
        [self add:@"chevron.left.forwardslash.chevron.right" title:nil hint:@"只读源码" parent:_mode];
        [self add:@"ellipsis" title:nil hint:@"更多阅读选项" parent:self];
        [self add:@"magnifyingglass" title:nil hint:@"查找  ⌘F" parent:self];
        [self add:@"chevron.down" title:nil hint:@"专注选项" parent:_exitPill].frame = NSMakeRect(27,1,25,26);
        _leave = [self add:@"arrow.down.right.and.arrow.up.left" title:nil hint:@"退出专注  Esc" parent:_exitPill];
        _leave.tag = JMDFocus;
        _leave.frame = NSMakeRect(2,1,26,26);
        _status = [NSTextField labelWithString:@"●  只读"];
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
- (void)selectTab:(id)sender { if (_onSelectTab) _onSelectTab([sender tag]); }
- (void)closeTab:(id)sender { if (_onCloseTab) _onCloseTab([sender tag]); }
- (void)switcher:(NSButton *)sender {
    NSMenu *menu = [NSMenu new];
    NSCountedSet *names = [[NSCountedSet alloc] initWithArray:[_tabs valueForKey:@"lastPathComponent"]];
    for (NSUInteger i=0;i<_tabs.count;i++) {
        NSString *name = _tabs[i].lastPathComponent;
        if ([names countForObject:name] > 1) name = _tabs[i].path.stringByAbbreviatingWithTildeInPath;
        NSMenuItem *entry = [menu addItemWithTitle:name action:@selector(selectTab:) keyEquivalent:@""];
        entry.tag = i;
        entry.state = i == _currentTab;
        entry.target = self;
        entry.toolTip = _tabs[i].path;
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
    _status.textColor = style.secondary;
    _exitPill.layer.backgroundColor = [style.chrome colorWithAlphaComponent:.92].CGColor;
    _exitPill.layer.borderColor = style.separator.CGColor;
    for (JMDButton *b in _buttons) {
        b.style = style;
        b.selected = (b.tag == JMDTree && tree) || (b.tag == JMDFocus && focus && b != _leave)
            || (b.tag == JMDRead && !source) || (b.tag == JMDSource && source);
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
    _mode.frame = NSMakeRect(w-144,y,68,28);
    _buttons[JMDRead].frame = NSMakeRect(1,1,33,26);
    _buttons[JMDSource].frame = NSMakeRect(34,1,33,26);
    _buttons[JMDFocus].frame = NSMakeRect(w-180,y,32,28);
    _mode.hidden = _buttons[JMDFind].hidden = _buttons[JMDFocus].hidden = _buttons[JMDMore].hidden = _home;
    _status.hidden = _home || w < 744;
    _status.frame = NSMakeRect(w-235,y+5,54,19);
    CGFloat room = MAX(0,w-(_status.hidden ? 194 : 249)-x);
    _filename.frame = NSMakeRect(x+9,y+5,room,19);
    [self layoutTabs:NSMakeRect(x+4,y+1,room+4,25)];
}
@end

@implementation JMDStatus {
    NSTrackingArea *_area;
    NSPopover *_popup;
    NSTextField *_label;
}
- (instancetype)initWithFrame:(NSRect)frame {
    if ((self = [super initWithFrame:frame])) {
        self.bordered = NO;
        self.wantsLayer = YES;
        self.layer.cornerRadius = 13;
        self.layer.borderWidth = 1;
        self.target = self;
        self.action = @selector(details:);
    }
    return self;
}
- (void)setCount:(NSUInteger)characters style:(JMDStyle *)style {
    self.layer.backgroundColor = [style.background colorWithAlphaComponent:.96].CGColor;
    self.layer.borderColor = style.separator.CGColor;
    self.attributedTitle = [[NSAttributedString alloc] initWithString:
        [NSString stringWithFormat:@"%lu  字",characters] attributes:@{
            NSForegroundColorAttributeName:style.foreground,
            NSFontAttributeName:[NSFont systemFontOfSize:12 weight:NSFontWeightMedium]}];
    [self setFrameSize:NSMakeSize(ceil(self.attributedTitle.size.width)+26,26)];
}
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (_area) [self removeTrackingArea:_area];
    _area = [[NSTrackingArea alloc] initWithRect:NSZeroRect options:NSTrackingInVisibleRect |
        NSTrackingActiveInKeyWindow | NSTrackingMouseEnteredAndExited owner:self userInfo:nil];
    [self addTrackingArea:_area];
}
- (void)mouseEntered:(NSEvent *)event { [self details:nil]; }
- (void)mouseExited:(NSEvent *)event { [_popup close]; }
- (void)viewDidHide { [_popup close]; [super viewDidHide]; }
- (void)setDetail:(NSString *)detail {
    _detail = detail.copy;
    _label.stringValue = detail;
    [self setAccessibilityHelp:detail];
}
- (void)details:(id)sender {
    if (!_popup) {
        _popup = [NSPopover new];
        _popup.behavior = NSPopoverBehaviorTransient;
        _popup.animates = NO;
        _label = [NSTextField labelWithString:self.detail];
        _label.maximumNumberOfLines = 4;
        _label.usesSingleLineMode = NO;
        _label.frame = NSMakeRect(16, 12, 178, 76);
        _popup.contentViewController = [NSViewController new];
        _popup.contentViewController.view = [[NSView alloc] initWithFrame:NSMakeRect(0,0,210,100)];
        [_popup.contentViewController.view addSubview:_label];
    }
    if (!_popup.shown) [_popup showRelativeToRect:self.bounds ofView:self preferredEdge:NSRectEdgeMaxY];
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
