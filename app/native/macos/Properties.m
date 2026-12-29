#import "Properties.h"

static NSTextField *label(NSString *text, BOOL bold) {
    NSTextField *field = [NSTextField labelWithString:text];
    field.font = [NSFont systemFontOfSize:12 weight:bold ? NSFontWeightSemibold : NSFontWeightRegular];
    field.lineBreakMode = NSLineBreakByTruncatingTail;
    return field;
}

static NSButton *button(NSString *title, id target, SEL action) {
    NSButton *b = [NSButton buttonWithTitle:title target:target action:action];
    b.bordered = NO;
    b.bezelStyle = NSBezelStyleRegularSquare;
    b.font = [NSFont systemFontOfSize:12];
    return b;
}

static void card(NSView *view, JMDStyle *style, CGFloat radius) {
    view.wantsLayer = YES;
    view.layer.cornerRadius = radius;
    view.layer.borderWidth = 1;
    view.layer.borderColor = style.separator.CGColor;
    view.layer.backgroundColor = style.background.CGColor;
}

// Small lists lay out at their natural height. Only the rows scroll, so a
// long YAML block never pushes the disclosure and source actions out of view.
@interface JMDFields : NSView
@property(nonatomic) BOOL compact;
- (void)updateStyle:(JMDStyle *)style fields:(NSArray<NSDictionary *> *)fields;
- (CGFloat)measure:(CGFloat)width;
- (void)fit:(NSScrollView *)scroll frame:(NSRect)frame;
@end

@implementation JMDFields {
    JMDStyle *_style;
    NSArray<NSDictionary *> *_fields;
    NSArray<NSArray<NSTextField *> *> *_rows;
    CGFloat _width, _height;
    BOOL _resetScroll;
}
- (BOOL)isFlipped { return YES; }
- (void)updateStyle:(JMDStyle *)style fields:(NSArray<NSDictionary *> *)fields {
    BOOL changed = ![_fields isEqual:fields];
    if (_style == style && !changed) return;
    if (changed) _resetScroll = YES;
    _style = style;
    _fields = fields.copy;
    _width = 0;
    self.subviews = @[];
    NSMutableArray *rows = [NSMutableArray array];
    for (NSDictionary *field in fields) {
        NSString *key = field[@"key"], *text = field[@"value"];
        NSInteger kind = [field[@"kind"] integerValue];
        BOOL tags = kind == 1 && text.length;
        NSTextField *name = label(key,NO);
        name.textColor = style.secondary;
        name.toolTip = key;
        name.usesSingleLineMode = NO;
        name.lineBreakMode = NSLineBreakByWordWrapping;
        name.maximumNumberOfLines = 0;
        [self addSubview:name];
        NSMutableArray *row = [NSMutableArray arrayWithObject:name];
        NSArray *values = tags ? [text componentsSeparatedByString:@"\n"] : @[text.length ? text : @"—"];
        for (NSString *string in values) {
            NSTextField *value = label(string,NO);
            value.textColor = kind == 2 ? style.secondary : style.foreground;
            value.toolTip = string;
            if (tags) {
                value.wantsLayer = YES;
                value.layer.backgroundColor = [style.foreground colorWithAlphaComponent:style.dark ? .1 : .055].CGColor;
                value.layer.cornerRadius = 5;
                value.alignment = NSTextAlignmentCenter;
            } else {
                value.selectable = YES;
                value.usesSingleLineMode = NO;
                value.lineBreakMode = NSLineBreakByWordWrapping;
                value.maximumNumberOfLines = 0;
            }
            [self addSubview:value];
            [row addObject:value];
        }
        [rows addObject:row];
    }
    _rows = rows;
    self.needsDisplay = YES;
}
- (CGFloat)measure:(CGFloat)width {
    if (width <= 0 || !_rows.count) return 0;
    if (_width == width) return _height;
    _width = width;
    CGFloat start = MAX(64,MIN(170,round(width*.24)))+12;
    CGFloat available = MAX(1,width-start);
    CGFloat y = 0, gap = _compact ? 3 : 5;
    for (NSArray<NSTextField *> *row in _rows) {
        y += gap;
        NSRect keyBounds = NSMakeRect(0,0,start-12,CGFLOAT_MAX);
        CGFloat keyHeight = MAX(18,ceil([row.firstObject.cell cellSizeForBounds:keyBounds].height));
        row.firstObject.frame = NSMakeRect(0,y,start-12,keyHeight);
        CGFloat x = start;
        for (NSUInteger i=1;i<row.count;i++) {
            NSTextField *value = row[i];
            if (value.selectable) {
                NSRect bounds = NSMakeRect(0,0,available,CGFLOAT_MAX);
                CGFloat h = MAX(18,ceil([value.cell cellSizeForBounds:bounds].height));
                value.frame = NSMakeRect(x,y,available,h);
                y += h-18;
            } else {
                CGFloat w = MIN(available,ceil(value.intrinsicContentSize.width)+10);
                if (x > start && x+w > width) { x = start; y += 22; }
                value.frame = NSMakeRect(x,y,w,18);
                x += w+5;
            }
        }
        y = MAX(NSMaxY(row.firstObject.frame),y+18)+gap;
    }
    _height = y;
    return y;
}
- (void)fit:(NSScrollView *)scroll frame:(NSRect)frame {
    scroll.hidden = NSIsEmptyRect(frame);
    if (scroll.hidden) return;
    scroll.frame = frame;
    CGFloat width = NSWidth(frame);
    if ([self measure:width] > NSHeight(frame) && scroll.scrollerStyle == NSScrollerStyleLegacy) {
        width -= [NSScroller scrollerWidthForControlSize:NSControlSizeSmall scrollerStyle:NSScrollerStyleLegacy];
    }
    self.frame = NSMakeRect(0,0,width,[self measure:width]);
    if (_resetScroll) {
        [self scrollPoint:NSZeroPoint];
        _resetScroll = NO;
    }
    self.needsDisplay = YES;
}
- (void)drawRect:(NSRect)dirty {
    if (_compact) return;
    [_style.separator setFill];
    for (NSArray<NSTextField *> *row in _rows)
        NSRectFillUsingOperation(NSMakeRect(0,NSMinY(row.firstObject.frame)-5,NSWidth(self.bounds),1),
                                 NSCompositingOperationSourceOver);
}
@end

static NSScrollView *fieldList(NSView *parent, JMDFields *fields) {
    NSScrollView *list = [NSScrollView new];
    list.hasVerticalScroller = YES;
    list.autohidesScrollers = YES;
    list.verticalScroller.controlSize = NSControlSizeSmall;
    list.drawsBackground = NO;
    list.documentView = fields;
    [parent addSubview:list];
    return list;
}

@implementation JMDProperties {
    NSButton *_summary, *_source, *_move, *_edit;
    JMDFields *_fields;
    NSScrollView *_scroll;
    BOOL _hasFields;
}
- (BOOL)isFlipped { return YES; }
- (instancetype)initWithFrame:(NSRect)frame {
    if ((self = [super initWithFrame:frame])) {
        _summary = button(@"  文档属性",self,@selector(disclose:));
        _summary.font = [NSFont systemFontOfSize:13 weight:NSFontWeightSemibold];
        _summary.imagePosition = NSImageLeft;
        _summary.alignment = NSTextAlignmentLeft;
        [_summary setAccessibilityLabel:@"文档属性"];
        _move = button(@"移至状态胶囊",self,@selector(move:));
        _source = button(@"查看源码",self,@selector(source:));
        _edit = button(@"编辑",self,@selector(edit:));
        for (NSButton *b in @[_summary,_move,_source,_edit]) [self addSubview:b];
        _fields = [JMDFields new];
        _scroll = fieldList(self,_fields);
        self.expanded = YES;
    }
    return self;
}
- (void)setExpanded:(BOOL)expanded {
    _expanded = expanded;
    _summary.image = [NSImage imageWithSystemSymbolName:expanded ? @"chevron.down" : @"chevron.right"
                              accessibilityDescription:nil];
    [_summary setAccessibilityExpanded:expanded];
    _scroll.hidden = !expanded;
    self.needsLayout = YES;
}
- (void)updateStyle:(JMDStyle *)style fields:(NSArray<NSDictionary *> *)fields {
    _hasFields = fields.count > 0;
    card(self,style,8);
    _summary.contentTintColor = style.foreground;
    _move.contentTintColor = style.secondary;
    _source.contentTintColor = style.accent;
    _edit.contentTintColor = style.accent;
    [_fields updateStyle:style fields:fields];
    self.needsLayout = YES;
}
- (CGFloat)heightForWidth:(CGFloat)width {
    if (!_hasFields || width <= 0) return 0;
    return _expanded ? MIN(224,42+[_fields measure:width-24]) : 34;
}
- (void)layout {
    [super layout];
    CGFloat w = NSWidth(self.bounds);
    _edit.hidden = !_onEdit;
    _move.hidden = w < (_edit.hidden ? 256 : 306);
    _source.frame = NSMakeRect(w-70,4,62,26);
    CGFloat extra = _edit.hidden ? 0 : 42;
    _edit.frame = NSMakeRect(w-112,4,40,26);
    _move.frame = NSMakeRect(w-160-extra,4,83,26);
    _summary.frame = NSMakeRect(10,4,MAX(0,w-extra-(_move.hidden ? 84 : 174)),26);
    if (_expanded) [_fields fit:_scroll frame:NSMakeRect(12,34,w-24,NSHeight(self.bounds)-42)];
}
- (void)disclose:(id)sender {
    self.expanded = !_expanded;
    if (_onToggle) _onToggle(_expanded);
}
- (void)move:(id)sender { if (_onPlacement) _onPlacement(NO); }
- (void)edit:(id)sender { if (_onEdit) _onEdit(sender); }
- (void)source:(id)sender { if (_onSource) _onSource(); }
@end

@interface JMDStatusCard : NSView
- (instancetype)initForStatus:(JMDStatus *)owner style:(JMDStyle *)style
                       fields:(NSArray<NSDictionary *> *)fields atTop:(BOOL)top source:(BOOL)source;
- (void)positionAbove:(JMDStatus *)status;
@end

@implementation JMDStatusCard {
    NSArray<NSTextField *> *_values;
    NSView *_line;
    NSButton *_jump;
    JMDFields *_fields;
    NSScrollView *_scroll;
    NSTextField *_placement;
    NSSwitch *_toggle;
}
- (BOOL)isFlipped { return YES; }
- (instancetype)initForStatus:(JMDStatus *)owner style:(JMDStyle *)style
                       fields:(NSArray<NSDictionary *> *)fields atTop:(BOOL)top source:(BOOL)source {
    if ((self = [super initWithFrame:NSZeroRect])) {
        card(self,style,12);
        NSShadow *shadow = [NSShadow new];
        shadow.shadowColor = [NSColor.blackColor colorWithAlphaComponent:.16];
        shadow.shadowBlurRadius = 16;
        shadow.shadowOffset = NSMakeSize(0,-4);
        self.shadow = shadow;
        [self addTrackingArea:[[NSTrackingArea alloc] initWithRect:NSZeroRect
            options:NSTrackingInVisibleRect|NSTrackingActiveInKeyWindow|NSTrackingMouseEnteredAndExited
            owner:owner userInfo:nil]];
        NSTextField *title = label(@"文档状态",YES);
        title.textColor = style.foreground;
        title.frame = NSMakeRect(12,10,160,18);
        [self addSubview:title];
        NSMutableArray *values = [NSMutableArray array];
        for (NSString *key in @[@"预计阅读",@"当前模式",@"文档宽度",@"编码格式"]) {
            NSTextField *name = label(key,NO), *value = label(@"",NO);
            name.textColor = style.secondary;
            name.frame = NSMakeRect(12,32+22*values.count,66,18);
            value.textColor = values.count == 3 ? style.secondary : style.foreground;
            if (values.count != 1) value.font = [NSFont monospacedSystemFontOfSize:12 weight:NSFontWeightRegular];
            value.alignment = NSTextAlignmentRight;
            [values addObject:value];
            [self addSubview:name];
            [self addSubview:value];
        }
        _values = values;
        if (fields.count) {
            _line = [NSView new];
            _line.wantsLayer = YES;
            _line.layer.backgroundColor = style.separator.CGColor;
            [self addSubview:_line];
            NSTextField *yaml = label(@"YAML 属性",YES);
            yaml.textColor = style.foreground;
            yaml.frame = NSMakeRect(12,134,120,18);
            [self addSubview:yaml];
            _jump = button(@"查看源码",owner,@selector(source:));
            _jump.contentTintColor = style.accent;
            [self addSubview:_jump];
            _placement = label(@"在文档顶部显示",NO);
            _placement.textColor = style.foreground;
            _toggle = [NSSwitch new];
            _toggle.controlSize = NSControlSizeSmall;
            _toggle.target = owner;
            _toggle.action = @selector(placement:);
            _toggle.state = top ? NSControlStateValueOn : NSControlStateValueOff;
            [_toggle setAccessibilityLabel:_placement.stringValue];
            [self addSubview:_toggle];
            [self addSubview:_placement];
            if (!top || source) {
                _fields = [JMDFields new];
                _fields.compact = YES;
                [_fields updateStyle:style fields:fields];
                _scroll = fieldList(self,_fields);
            }
        }
    }
    return self;
}
- (void)positionAbove:(JMDStatus *)status {
    NSRect bounds = status.superview.bounds;
    CGFloat w = MIN(288,NSWidth(bounds)-28);
    CGFloat x = MIN(NSMinX(status.frame),NSWidth(bounds)-w-14), y = NSMaxY(status.frame)+6;
    CGFloat available = MIN(416,NSHeight(bounds)-y-46);
    CGFloat listHeight = MAX(0,MIN([_fields measure:w-24],available-192));
    CGFloat h = _placement ? 192+listHeight : 126;
    self.frame = NSMakeRect(x,y,w,h);
    NSArray *lines = [status.detail componentsSeparatedByString:@"\n"];
    for (NSUInteger i=0;i<_values.count;i++) {
        NSString *value = i < lines.count ? lines[i] : @"";
        if (i == 2) value = [value stringByReplacingOccurrencesOfString:@"正文宽度  " withString:@""];
        _values[i].stringValue = value;
        _values[i].toolTip = value;
        _values[i].frame = NSMakeRect(78,32+22*i,w-90,18);
    }
    if (_placement) {
        _line.frame = NSMakeRect(12,124,w-24,1);
        _jump.frame = NSMakeRect(w-68,130,62,24);
        _placement.frame = NSMakeRect(12,h-28,w-66,18);
        _toggle.frame = NSMakeRect(w-46,h-32,34,22);
        [_fields fit:_scroll frame:NSMakeRect(12,154,w-24,listHeight)];
    }
}
@end

@implementation JMDStatus {
    JMDStyle *_style;
    NSArray<NSDictionary *> *_fields;
    BOOL _top, _source, _pinned;
    JMDStatusCard *_card;
    id _monitor;
}
- (instancetype)initWithFrame:(NSRect)frame {
    if ((self = [super initWithFrame:frame])) {
        self.bordered = NO;
        self.target = self;
        self.action = @selector(details:);
        [self addTrackingArea:[[NSTrackingArea alloc] initWithRect:NSZeroRect
            options:NSTrackingInVisibleRect|NSTrackingActiveInKeyWindow|NSTrackingMouseEnteredAndExited
            owner:self userInfo:nil]];
    }
    return self;
}
- (void)setCount:(NSUInteger)characters style:(JMDStyle *)style {
    card(self,style,13);
    NSString *count = [NSString stringWithFormat:@"%lu 字",characters];
    self.attributedTitle = [[NSAttributedString alloc] initWithString:count attributes:@{
        NSForegroundColorAttributeName:style.foreground,
        NSFontAttributeName:[NSFont monospacedSystemFontOfSize:12 weight:NSFontWeightRegular]}];
    [self setAccessibilityLabel:[@"文档状态，" stringByAppendingString:count]];
    [self setFrameSize:NSMakeSize(ceil(self.attributedTitle.size.width)+24,26)];
    if (_style != style) {
        _style = style;
        if (_card) [self showCard];
    }
}
- (void)configure:(NSArray<NSDictionary *> *)fields atTop:(BOOL)top source:(BOOL)source {
    if (_top == top && _source == source && [_fields isEqual:fields]) return;
    _top = top;
    _source = source;
    _fields = fields.copy;
    if (_card) [self showCard];
}
- (void)setDetail:(NSString *)detail {
    _detail = detail.copy;
    [self setAccessibilityHelp:detail];
    [_card positionAbove:self];
}
- (void)setFrameOrigin:(NSPoint)origin {
    [super setFrameOrigin:origin];
    [_card positionAbove:self];
}
- (void)showCard {
    if (!self.superview || self.hiddenOrHasHiddenAncestor) return;
    [_card removeFromSuperview];
    _card = [[JMDStatusCard alloc] initForStatus:self style:_style fields:_fields atTop:_top source:_source];
    [_card positionAbove:self];
    [self.superview addSubview:_card];
    [self setAccessibilityExpanded:YES];
    if (!_monitor) {
        __weak JMDStatus *weak = self;
        _monitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskLeftMouseDown |
            NSEventMaskRightMouseDown handler:^NSEvent *(NSEvent *e) {
                JMDStatus *status = weak;
                if (status && (status.window != e.window ||
                    (![status containsEvent:e in:status] && ![status containsEvent:e in:status->_card])))
                    [status escape];
                return e;
            }];
    }
}
- (BOOL)containsEvent:(NSEvent *)event in:(NSView *)view {
    return NSPointInRect([view convertPoint:event.locationInWindow fromView:nil],view.bounds);
}
- (void)mouseEntered:(NSEvent *)event {
    [NSObject cancelPreviousPerformRequestsWithTarget:self selector:@selector(hideUnlessPinned) object:nil];
    if (!_card) [self showCard];
}
- (void)mouseExited:(NSEvent *)event {
    if (!_pinned) [self performSelector:@selector(hideUnlessPinned) withObject:nil afterDelay:.16];
}
- (void)hideUnlessPinned { if (!_pinned) [self escape]; }
- (void)details:(id)sender {
    if (_pinned) { [self escape]; return; }
    if (!_card) [self showCard];
    _pinned = _card != nil;
}
- (void)source:(id)sender {
    [self escape];
    if (_onSource) _onSource();
}
- (void)placement:(NSSwitch *)sender {
    if (_onPlacement) _onPlacement(sender.state == NSControlStateValueOn);
}
- (BOOL)escape {
    if (!_card) return NO;
    [NSObject cancelPreviousPerformRequestsWithTarget:self selector:@selector(hideUnlessPinned) object:nil];
    _pinned = NO;
    [_card removeFromSuperview];
    _card = nil;
    if (_monitor) [NSEvent removeMonitor:_monitor];
    _monitor = nil;
    [self setAccessibilityExpanded:NO];
    return YES;
}
- (void)viewDidHide { [self escape]; [super viewDidHide]; }
- (void)viewWillMoveToSuperview:(NSView *)view {
    if (!view) [self escape];
    [super viewWillMoveToSuperview:view];
}
- (void)dealloc { if (_monitor) [NSEvent removeMonitor:_monitor]; }
@end
