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
    return [self files:sender].count ? NSDragOperationCopy : NSDragOperationNone;
}
- (BOOL)performDragOperation:(id<NSDraggingInfo>)sender {
    NSArray *files = [self files:sender];
    if (!files.count || !self.onFiles) return NO;
    self.onFiles(files);
    return YES;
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
- (void)updateStyle:(JMDStyle *)style source:(BOOL)source focused:(BOOL)focus tree:(BOOL)tree {
    _style = style;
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
        button.hidden = (w < 695 && index == JMDAbout) || (w < 624 && index == JMDPreferences)
            || (w < 540 && index == JMDView);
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
    _status.hidden = w < 744;
    _status.frame = NSMakeRect(w-235,y+5,54,19);
    _filename.frame = NSMakeRect(x+9,y+5,MAX(0,w-(_status.hidden ? 194 : 249)-x),19);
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
