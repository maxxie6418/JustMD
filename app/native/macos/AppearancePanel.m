#import "AppearancePanel.h"
#import "Core.h"

static NSColor *color(uint32_t rgb) {
    return [NSColor colorWithSRGBRed:(rgb>>16)/255.0 green:((rgb>>8)&255)/255.0 blue:(rgb&255)/255.0 alpha:1];
}

// Match the sidebar, canvas and accent of the actual theme in each swatch.
static NSImage *chip(NSInteger theme) {
    JMDPalette palette = jmd_palette(theme, false);
    return [NSImage imageWithSize:NSMakeSize(18,18) flipped:YES drawingHandler:^BOOL(NSRect rect) {
        NSBezierPath *mask = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(rect,.5,.5) xRadius:4 yRadius:4];
        [NSGraphicsContext saveGraphicsState];
        [mask addClip];
        [color(palette.background) setFill];
        NSRectFill(rect);
        [color(palette.chrome) setFill];
        NSRectFill(NSMakeRect(0,0,7,18));
        [color(palette.accent) setFill];
        [[NSBezierPath bezierPathWithOvalInRect:NSMakeRect(10,6,5,5)] fill];
        [NSGraphicsContext restoreGraphicsState];
        [[color(palette.foreground) colorWithAlphaComponent:.18] setStroke];
        [mask stroke];
        return YES;
    }];
}

@interface JMDPaletteButton : NSButton
@property(nonatomic) JMDStyle *style;
@end

@implementation JMDPaletteButton {
    BOOL _hover;
}
- (instancetype)initWithFrame:(NSRect)frame {
    if ((self = [super initWithFrame:frame])) {
        self.bordered = NO;
        self.bezelStyle = NSBezelStyleRegularSquare;
        self.font = [NSFont systemFontOfSize:12];
        [self addTrackingArea:[[NSTrackingArea alloc] initWithRect:NSZeroRect
            options:NSTrackingInVisibleRect|NSTrackingMouseEnteredAndExited|NSTrackingActiveInKeyWindow
            owner:self userInfo:nil]];
    }
    return self;
}
- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)becomeFirstResponder {
    self.needsDisplay = YES;
    return [super becomeFirstResponder];
}
- (BOOL)resignFirstResponder {
    self.needsDisplay = YES;
    return [super resignFirstResponder];
}
- (void)mouseEntered:(NSEvent *)event { _hover = YES; self.needsDisplay = YES; }
- (void)mouseExited:(NSEvent *)event { _hover = NO; self.needsDisplay = YES; }
- (void)drawRect:(NSRect)rect {
    BOOL selected = self.state == NSControlStateValueOn;
    NSBezierPath *box = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(self.bounds,.5,.5) xRadius:6 yRadius:6];
    NSColor *fill = self.highlighted || selected ? [_style.accent colorWithAlphaComponent:self.highlighted ? .20 : .12]
        : [_style.foreground colorWithAlphaComponent:_hover ? .08 : (_style.dark ? .055 : .035)];
    [fill setFill];
    [box fill];
    if (selected) { [_style.accent setStroke]; [box stroke]; }
    if (self.window.firstResponder == self) {
        NSBezierPath *focus = [NSBezierPath bezierPathWithRoundedRect:NSInsetRect(self.bounds,1,1) xRadius:6 yRadius:6];
        [NSColor.keyboardFocusIndicatorColor setStroke];
        focus.lineWidth = 2;
        [focus stroke];
    }
    CGFloat y = floor((NSHeight(self.bounds)-18)/2);
    if (self.tag) {
        [self.image drawInRect:NSMakeRect(7,y,18,18) fromRect:NSZeroRect operation:NSCompositingOperationSourceOver
                      fraction:1 respectFlipped:YES hints:nil];
    } else {
        NSRect disc = NSMakeRect(8,y+1,16,16);
        NSBezierPath *outline = [NSBezierPath bezierPathWithOvalInRect:disc];
        [NSGraphicsContext saveGraphicsState];
        [outline addClip];
        [_style.foreground setFill];
        NSRectFill(NSMakeRect(8,y+1,8,16));
        [NSGraphicsContext restoreGraphicsState];
        [_style.foreground setStroke];
        [outline stroke];
    }
    NSDictionary *attrs = @{NSFontAttributeName:self.font, NSForegroundColorAttributeName:_style.foreground};
    y = floor((NSHeight(self.bounds)-[self.title sizeWithAttributes:attrs].height)/2);
    [self.title drawAtPoint:NSMakePoint(31,y) withAttributes:attrs];
}
@end

@interface JMDStyleContent : NSView
@end
@implementation JMDStyleContent
- (BOOL)isFlipped { return YES; }
@end

@implementation JMDAppearancePanel {
    NSScrollView *_scroll;
    JMDStyleContent *_content;
    NSButton *_close, *_previous, *_next, *_reset;
    NSPopUpButton *_family;
    NSSwitch *_paper;
    NSArray<JMDPaletteButton *> *_colors;
    NSArray<NSSlider *> *_sliders;
    NSArray<NSTextField *> *_outputs;
    NSArray<NSView *> *_rules;
    NSArray<NSControl *> *_controls;
    NSTextField *_title;
    JMDStyle *_style;
}

- (BOOL)isFlipped { return YES; }

- (NSButton *)button:(NSString *)symbol hint:(NSString *)hint action:(SEL)action parent:(NSView *)parent {
    NSImage *icon = [NSImage imageWithSystemSymbolName:symbol accessibilityDescription:hint];
    NSButton *button = [NSButton buttonWithImage:icon target:self action:action];
    button.bordered = NO;
    button.bezelStyle = NSBezelStyleRegularSquare;
    button.toolTip = hint;
    [button setAccessibilityLabel:hint];
    [parent addSubview:button];
    return button;
}

- (void)label:(NSString *)name y:(CGFloat)y bold:(BOOL)bold {
    NSTextField *label = [NSTextField labelWithString:name];
    label.font = [NSFont systemFontOfSize:12 weight:bold ? NSFontWeightSemibold : NSFontWeightRegular];
    label.tag = bold;
    label.frame = NSMakeRect(13,y,116,18);
    [_content addSubview:label];
}

- (instancetype)initWithFrame:(NSRect)frame {
    if ((self = [super initWithFrame:frame])) {
        self.wantsLayer = YES;
        self.layer.borderWidth = 1;
        self.layer.cornerRadius = 12;
        self.layer.shadowRadius = 16;
        self.layer.shadowOffset = CGSizeMake(0,-4);
        self.layer.shadowOpacity = .13;

        _title = [NSTextField labelWithString:@"主题风格"];
        _title.font = [NSFont systemFontOfSize:13 weight:NSFontWeightSemibold];
        _title.frame = NSMakeRect(13,12,120,19);
        [self addSubview:_title];
        _close = [self button:@"xmark" hint:@"关闭主题风格（Esc）" action:@selector(closePanel:) parent:self];

        _scroll = [NSScrollView new];
        _scroll.drawsBackground = NO;
        _scroll.hasVerticalScroller = YES;
        _scroll.autohidesScrollers = YES;
        _scroll.automaticallyAdjustsContentInsets = NO;
        _scroll.verticalScrollElasticity = NSScrollElasticityNone;
        _content = [JMDStyleContent new];
        _scroll.documentView = _content;
        [self addSubview:_scroll];
        _rules = @[[NSView new],[NSView new],[NSView new]];
        for (NSView *rule in _rules) rule.wantsLayer = YES;
        [self addSubview:_rules[0]];
        [_content addSubview:_rules[1]];
        [_content addSubview:_rules[2]];

        [self label:@"主题色" y:13 bold:YES];
        [self label:@"浅色" y:36 bold:NO];
        [self label:@"暖色护眼" y:89 bold:NO];
        [self label:@"深色（低反差）" y:175 bold:NO];
        NSMutableArray *colors = [NSMutableArray array];
        for (NSString *name in JMDStyle.names) {
            JMDPaletteButton *button = [JMDPaletteButton new];
            button.target = self;
            button.action = @selector(palette:);
            button.tag = colors.count;
            button.title = name;
            [button setAccessibilityLabel:name];
            button.toolTip = name;
            if (button.tag) button.image = chip(button.tag);
            [_content addSubview:button];
            [colors addObject:button];
        }
        _colors = colors;
        [self label:@"正文字体" y:247 bold:YES];
        _previous = [self button:@"chevron.left" hint:@"上一种字体" action:@selector(step:) parent:_content];
        _family = [[NSPopUpButton alloc] initWithFrame:NSZeroRect pullsDown:NO];
        [_family addItemsWithTitles:@[@"跟随主题",@"系统字体",@"宋体",@"等宽"]];
        _family.target = self;
        _family.action = @selector(font:);
        _family.font = [NSFont systemFontOfSize:12];
        [_family setAccessibilityLabel:@"正文字体"];
        [_content addSubview:_family];
        _next = [self button:@"chevron.right" hint:@"下一种字体" action:@selector(step:) parent:_content];

        [self label:@"正文与段落" y:292 bold:YES];
        _reset = [NSButton buttonWithTitle:@"恢复默认" target:self action:@selector(resetBody:)];
        _reset.bordered = NO;
        _reset.bezelStyle = NSBezelStyleRegularSquare;
        _reset.font = [NSFont systemFontOfSize:12];
        _reset.toolTip = @"恢复默认字号、行高和段落间距";
        [_content addSubview:_reset];
        _sliders = @[[NSSlider sliderWithValue:16 minValue:12 maxValue:32 target:self action:@selector(change:)],
                     [NSSlider sliderWithValue:165 minValue:120 maxValue:220 target:self action:@selector(change:)],
                     [NSSlider sliderWithValue:9 minValue:0 maxValue:30 target:self action:@selector(change:)]];
        NSMutableArray *outputs = [NSMutableArray array];
        for (NSInteger i = 0; i < _sliders.count; i++) {
            NSString *name = @[@"字号",@"行高",@"段落间距"][i];
            [self label:name y:322+30*i bold:NO];
            NSSlider *slider = _sliders[i];
            slider.identifier = @[@"fontSize",@"lineHeight",@"paragraph"][i];
            slider.continuous = YES;
            slider.controlSize = NSControlSizeSmall;
            [slider setAccessibilityLabel:name];
            [_content addSubview:slider];
            NSTextField *output = [NSTextField labelWithString:@""];
            output.alignment = NSTextAlignmentRight;
            output.font = [NSFont monospacedDigitSystemFontOfSize:12 weight:NSFontWeightRegular];
            [_content addSubview:output];
            [outputs addObject:output];
        }
        _outputs = outputs;
        [self label:@"纸张模式" y:416 bold:NO];
        _paper = [NSSwitch new];
        _paper.controlSize = NSControlSizeSmall;
        _paper.target = self;
        _paper.action = @selector(paper:);
        [_paper setAccessibilityLabel:@"纸张模式"];
        [_content addSubview:_paper];

        // Follow the visible order when navigating a floating panel with Tab.
        _controls = [colors arrayByAddingObjectsFromArray:@[_previous,_family,_next,_reset,
            _sliders[0],_sliders[1],_sliders[2],_paper,_close]];
    }
    return self;
}

- (void)layout {
    [super layout];
    CGFloat width = NSWidth(self.bounds);
    _close.frame = NSMakeRect(width-38,8,26,26);
    _rules[0].frame = NSMakeRect(1,42,width-2,1);
    _scroll.frame = NSMakeRect(1,43,MAX(0,width-2),MAX(0,NSHeight(self.bounds)-45));
    [_scroll tile];
    _content.frame = NSMakeRect(0,0,MAX(236,_scroll.contentSize.width),445);
    CGFloat right = NSWidth(_content.bounds)-13;
    _rules[1].frame = NSMakeRect(13,231,right-13,1);
    _rules[2].frame = NSMakeRect(13,278,right-13,1);
    _colors.firstObject.frame = NSMakeRect(right-94,7,94,28);
    CGFloat column = (right-13+5)/3;
    for (NSInteger i = 1; i < _colors.count; i++) {
        NSInteger start = i < 4 ? 1 : i < 8 ? 4 : 8;
        CGFloat y = i < 4 ? 54 : i < 8 ? 107 : 193;
        CGFloat x = 13+column*((i-start)%3);
        _colors[i].frame = NSMakeRect(round(x),y+33*((i-start)/3),round(x+column)-round(x)-5,28);
    }
    _previous.frame = NSMakeRect(73,241,26,26);
    _family.frame = NSMakeRect(101,241,right-129,26);
    _next.frame = NSMakeRect(right-26,241,26,26);
    _reset.frame = NSMakeRect(right-54,288,56,24);
    for (NSInteger i = 0; i < _sliders.count; i++) {
        _sliders[i].frame = NSMakeRect(73,318+30*i,right-129,24);
        _outputs[i].frame = NSMakeRect(right-52,322+30*i,52,18);
    }
    _paper.frame = NSMakeRect(right-34,413,34,22);
}

- (void)updateStyle:(JMDStyle *)style defaults:(NSUserDefaults *)defaults {
    _style = style;
    self.layer.backgroundColor = style.background.CGColor;
    self.layer.borderColor = style.separator.CGColor;
    for (NSView *rule in _rules) rule.layer.backgroundColor = style.separator.CGColor;
    _title.textColor = style.foreground;
    for (NSView *child in _content.subviews) {
        if ([child isKindOfClass:NSTextField.class]) {
            NSTextField *label = (NSTextField *)child;
            label.textColor = label.tag ? style.foreground : style.secondary;
        }
    }
    for (NSButton *button in @[_close,_previous,_next]) button.contentTintColor = style.secondary;
    _reset.contentTintColor = style.accent;
    for (JMDPaletteButton *button in _colors) {
        button.style = style;
        button.state = button.tag == style.theme;
        button.needsDisplay = YES;
    }
    [_family selectItemAtIndex:MAX(0,MIN(style.family,_family.numberOfItems-1))];
    NSInteger values[] = {style.fontSize,style.lineHeight,style.paragraph};
    for (NSInteger i = 0; i < _sliders.count; i++) {
        _sliders[i].trackFillColor = style.accent;
        _sliders[i].integerValue = values[i];
        _outputs[i].stringValue = i == 1 ? [NSString stringWithFormat:@"%.2f",values[i]/100.0]
                                          : [NSString stringWithFormat:@"%ld px",values[i]];
    }
    _paper.state = [defaults boolForKey:@"paper"];
}

- (void)focusCloseButton {
    [_content scrollPoint:NSZeroPoint];
    [self.window makeFirstResponder:_close];
}
- (void)focusFontSize {
    NSSlider *slider = _sliders.firstObject;
    [slider scrollRectToVisible:NSInsetRect(slider.bounds,0,-30)];
    [self.window makeFirstResponder:slider];
}
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    if (self.hiddenOrHasHiddenAncestor) return NO;
    NSUInteger index = [_controls indexOfObjectIdenticalTo:(id)self.window.firstResponder];
    if (index == NSNotFound || event.modifierFlags &
        (NSEventModifierFlagControl|NSEventModifierFlagCommand|NSEventModifierFlagOption))
        return [super performKeyEquivalent:event];
    if (event.keyCode == 48) {
        NSUInteger count = _controls.count;
        index = (index + (event.modifierFlags & NSEventModifierFlagShift ? count-1 : 1)) % count;
        NSControl *control = _controls[index];
        [control scrollRectToVisible:NSInsetRect(control.bounds,0,-3)];
        return [self.window makeFirstResponder:control];
    }
    if ((event.keyCode == 36 || event.keyCode == 76 || event.keyCode == 49)
        && ![_controls[index] isKindOfClass:NSSlider.class]) {
        if (!event.isARepeat) [_controls[index] performClick:self];
        return YES;
    }
    return [super performKeyEquivalent:event];
}
- (void)closePanel:(id)sender { if (_onClose) _onClose(); }
- (void)palette:(NSButton *)button { if (_onChange) _onChange(@"palette",button.tag); }
- (void)paper:(NSSwitch *)button { if (_onChange) _onChange(@"paper",button.state); }
- (void)font:(NSPopUpButton *)button { if (_onChange) _onChange(@"family",button.indexOfSelectedItem); }
- (void)step:(NSButton *)button {
    NSInteger count = _family.numberOfItems;
    NSInteger index = (_family.indexOfSelectedItem + (button == _previous ? -1 : 1) + count) % count;
    if (_onChange) _onChange(@"family",index);
}
- (void)change:(NSSlider *)slider {
    NSInteger value = lround(slider.doubleValue);
    if (_onChange && value != [[_style valueForKey:slider.identifier] integerValue])
        _onChange(slider.identifier,value);
}
- (void)resetBody:(id)sender {
    for (NSSlider *slider in _sliders) {
        slider.doubleValue = slider == _sliders[0] ? 16 : slider == _sliders[1] ? 165 : 9;
        [self change:slider];
    }
}
@end
