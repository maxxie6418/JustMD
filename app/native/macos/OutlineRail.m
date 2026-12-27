#import "OutlineRail.h"

static const CGFloat RowHeight = 21;
static const CGFloat HeaderHeight = 29;
static const CGFloat RailWidth = 30;

@implementation JMDOutlineRail {
    NSArray<NSString *> *_titles;
    NSArray<NSNumber *> *_levels;
    NSColor *_foreground, *_secondary, *_accent, *_background;
    NSButton *_pin;
    NSTrackingArea *_tracking;
    CGFloat _offset, _downY;
    NSInteger _hover, _pressed, _previousHover;
    BOOL _peek, _dragging;
    NSTimer *_transition;
    NSTimeInterval _started;
}

- (instancetype)initWithFrame:(NSRect)frame {
    if ((self = [super initWithFrame:frame])) {
        _currentIndex = _hover = _pressed = _previousHover = -1;
        _pin = [NSButton buttonWithImage:[NSImage imageWithSystemSymbolName:@"pin" accessibilityDescription:nil]
                                 target:self action:@selector(togglePin:)];
        _pin.bordered = NO;
        _pin.hidden = YES;
        [self addSubview:_pin];
        [self setForeground:NSColor.labelColor secondary:NSColor.secondaryLabelColor
                     accent:NSColor.controlAccentColor background:NSColor.textBackgroundColor];
    }
    return self;
}

- (BOOL)isFlipped { return YES; }
- (NSInteger)headingCount { return _titles.count; }
- (BOOL)expanded { return _mode == 1 || _peek; }
- (BOOL)available { return _mode != 2 && _titles.count && !NSIsEmptyRect(self.bounds); }

- (void)setForeground:(NSColor *)foreground secondary:(NSColor *)secondary
               accent:(NSColor *)accent background:(NSColor *)background {
    _foreground = foreground;
    _secondary = secondary;
    _accent = accent;
    _background = background;
    _pin.contentTintColor = _mode == 1 ? accent : secondary;
    self.needsDisplay = YES;
}

- (void)setTitles:(NSArray<NSString *> *)titles levels:(NSArray<NSNumber *> *)levels {
    _titles = titles.copy;
    _levels = levels.copy;
    _offset = 0;
    _currentIndex = -1;
    [self resetInteraction];
}

- (void)setMode:(NSInteger)mode {
    if (mode == _mode && !_peek) return;
    _mode = mode;
    [self resetInteraction];
}

- (void)resetInteraction {
    if (self.window.firstResponder == self) [self.window makeFirstResponder:self.nextKeyView];
    _peek = _dragging = NO;
    _hover = _pressed = _previousHover = -1;
    [_transition invalidate];
    _transition = nil;
    [self refreshPanel];
}

- (void)refreshPanel {
    _pin.hidden = !self.available || !self.expanded;
    _pin.toolTip = _mode == 1 ? @"自动收起为刻度尺" : @"固定大纲";
    [_pin setAccessibilityLabel:_pin.toolTip];
    _pin.image = [NSImage imageWithSystemSymbolName:_mode == 1 ? @"pin.fill" : @"pin" accessibilityDescription:nil];
    _pin.contentTintColor = _mode == 1 ? _accent : _secondary;
    self.needsLayout = YES;
    self.needsDisplay = YES;
}

- (void)togglePin:(id)sender {
    self.mode = _mode == 1 ? 0 : 1;
    if (_onModeChange) _onModeChange(_mode);
}

// Rows keep the same positions when labels appear, including during a drag.
- (NSRect)listRect {
    CGFloat w = NSWidth(self.bounds), h = NSHeight(self.bounds);
    CGFloat top = MIN(floor(h / 2), MAX(HeaderHeight, floor(h * .22)));
    CGFloat height = MIN(_titles.count * RowHeight, MIN(h - top, MAX(RowHeight, floor(h * .57 / RowHeight) * RowHeight)));
    CGFloat width = MIN(w, self.expanded ? 190 : RailWidth);
    return NSMakeRect(w - width, top, width, height);
}

- (NSRect)interactiveRect {
    NSRect rect = self.listRect;
    if (self.expanded) {
        rect.origin.y -= HeaderHeight;
        rect.size.height += HeaderHeight + 5;
    }
    return rect;
}

- (void)layout {
    [super layout];
    NSRect list = self.listRect;
    _pin.hidden = !self.available || !self.expanded;
    _pin.frame = NSMakeRect(NSMaxX(list) - 27, NSMinY(list) - HeaderHeight + 3, 23, 23);
    [self scrollTo:_offset];
}

- (NSRect)rectForHeadingAtIndex:(NSInteger)index {
    if (!self.available || index < 0 || index >= self.headingCount) return NSZeroRect;
    NSRect list = self.listRect;
    NSRect row = NSMakeRect(NSMinX(list), NSMinY(list) + index * RowHeight - _offset, NSWidth(list), RowHeight);
    return NSIntersectionRect(row, list);
}

- (NSInteger)indexAt:(NSPoint)point {
    NSRect list = self.listRect;
    if (!self.available || !NSPointInRect(point, list)) return -1;
    NSInteger index = floor((point.y - NSMinY(list) + _offset) / RowHeight);
    return index < self.headingCount ? index : -1;
}

- (void)scrollTo:(CGFloat)offset {
    CGFloat limit = self.headingCount * RowHeight - NSHeight(self.listRect);
    _offset = MAX(0, MIN(offset, limit));
    self.needsDisplay = YES;
}

- (void)setCurrentIndex:(NSInteger)index {
    index = index >= 0 && index < self.headingCount ? index : -1;
    if (_currentIndex == index) return;
    _currentIndex = index;
    if (!_dragging && index >= 0) {
        CGFloat y = index * RowHeight, height = NSHeight(self.listRect);
        if (y < _offset || y + RowHeight > _offset + height) [self scrollTo:y - floor(height / (2 * RowHeight)) * RowHeight];
    }
    self.needsDisplay = YES;
}

- (void)drawLabel:(NSString *)label rect:(NSRect)rect color:(NSColor *)color bold:(BOOL)bold {
    if (NSIsEmptyRect(rect)) return;
    NSMutableParagraphStyle *style = [NSMutableParagraphStyle new];
    style.lineBreakMode = NSLineBreakByTruncatingTail;
    NSFont *font = [NSFont systemFontOfSize:12 weight:bold ? NSFontWeightSemibold : NSFontWeightRegular];
    [label drawInRect:rect withAttributes:@{NSFontAttributeName:font, NSForegroundColorAttributeName:color,
                                           NSParagraphStyleAttributeName:style}];
}

- (void)drawRect:(NSRect)dirtyRect {
    if (!self.available) return;
    NSRect list = self.listRect;
    if (self.expanded) {
        NSRect panel = NSInsetRect(self.interactiveRect, .5, .5);
        NSBezierPath *path = [NSBezierPath bezierPathWithRoundedRect:panel xRadius:9 yRadius:9];
        [[_background colorWithAlphaComponent:.97] setFill];
        [path fill];
        [[_secondary colorWithAlphaComponent:.15] setStroke];
        [path stroke];
        [self drawLabel:[NSString stringWithFormat:@"大纲   %ld", self.headingCount]
                   rect:NSMakeRect(NSMinX(panel) + 10, NSMinY(panel) + 6, NSWidth(panel) - 42, 18)
                  color:_secondary bold:NO];
    }
    // Only draw visible rows. The ruler's hover label is outside its hit area.
    [NSGraphicsContext saveGraphicsState];
    NSRectClip(list);
    CGFloat t = _transition ? MIN(1, (NSProcessInfo.processInfo.systemUptime - _started) / .12) : 1;
    t = 1 - pow(1 - t, 3);
    NSInteger first = floor(_offset / RowHeight);
    NSInteger end = MIN(self.headingCount, ceil((_offset + NSHeight(list)) / RowHeight));
    for (NSInteger i = first; i < end; ++i) {
        CGFloat y = NSMinY(list) + i * RowHeight - _offset;
        NSInteger level = i < (NSInteger)_levels.count ? _levels[i].integerValue : 1;
        BOOL current = i == _currentIndex, hovered = i == _hover;
        CGFloat width = current ? 20 : level <= 1 ? 12 : level == 2 ? 8 : 5;
        CGFloat opacity = current ? .9 : .3;
        CGFloat near = _hover < 0 ? 0 : MAX(0, 3 - labs(i - _hover));
        CGFloat previous = _previousHover < 0 ? 0 : MAX(0, 3 - labs(i - _previousHover));
        CGFloat strength = previous + (near - previous) * t;
        if (!self.expanded && strength > 0) {
            width = MAX(width, 9 + strength * 4);
            opacity = MAX(opacity, .3 + strength * .22);
        }
        if (hovered) { width = 22; opacity = 1; }
        NSColor *ink = current ? _accent : hovered ? _foreground : _secondary;
        [[ink colorWithAlphaComponent:opacity] setFill];
        CGFloat h = hovered ? 3 : 2;
        NSRect tick = NSMakeRect(NSMaxX(list) - 4 - width, floor(y + (RowHeight - h) / 2), width, h);
        [[NSBezierPath bezierPathWithRoundedRect:tick xRadius:h/2 yRadius:h/2] fill];
        if (self.expanded) {
            CGFloat indent = 10 + MIN(4, MAX(0, level - 1)) * 5;
            [self drawLabel:_titles[i] rect:NSMakeRect(NSMinX(list) + indent, y + 2, NSWidth(list) - indent - 31, 17)
                      color:ink bold:current];
        }
    }
    [NSGraphicsContext restoreGraphicsState];
    if (!self.expanded && !_dragging && _hover >= first && _hover < end && NSWidth(self.bounds) > 54) {
        NSString *label = _titles[_hover];
        CGFloat limit = NSMaxX(list) - 34;
        CGFloat w = MIN(limit, ceil([label sizeWithAttributes:@{NSFontAttributeName:[NSFont systemFontOfSize:12]}].width) + 16);
        CGFloat y = NSMidY([self rectForHeadingAtIndex:_hover]) - RowHeight / 2;
        NSRect bubble = NSMakeRect(limit - w, y, w, RowHeight);
        [_background setFill];
        [[NSBezierPath bezierPathWithRoundedRect:bubble xRadius:6 yRadius:6] fill];
        [self drawLabel:label rect:NSInsetRect(bubble, 8, 2) color:_foreground bold:NO];
    }
}

- (NSView *)hitTest:(NSPoint)point {
    if (!self.available || !NSPointInRect([self convertPoint:point fromView:self.superview], self.interactiveRect)) return nil;
    return [super hitTest:point];
}

- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (_tracking) [self removeTrackingArea:_tracking];
    _tracking = [[NSTrackingArea alloc] initWithRect:NSZeroRect options:NSTrackingInVisibleRect |
        NSTrackingActiveInKeyWindow | NSTrackingMouseEnteredAndExited | NSTrackingMouseMoved owner:self userInfo:nil];
    [self addTrackingArea:_tracking];
}

- (void)setHover:(NSInteger)index {
    if (_hover == index) return;
    _previousHover = _hover;
    _hover = index;
    [_transition invalidate];
    _transition = nil;
    if (!self.expanded && !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion) {
        __weak JMDOutlineRail *weak = self;
        _started = NSProcessInfo.processInfo.systemUptime;
        _transition = [NSTimer scheduledTimerWithTimeInterval:1.0/60 repeats:YES block:^(NSTimer *timer) {
            JMDOutlineRail *rail = weak;
            if (!rail || NSProcessInfo.processInfo.systemUptime - rail->_started >= .12) {
                [timer invalidate];
                if (rail) rail->_transition = nil;
            }
            rail.needsDisplay = YES;
        }];
    }
    self.needsDisplay = YES;
}

- (NSPoint)point:(NSEvent *)event { return [self convertPoint:event.locationInWindow fromView:nil]; }

- (void)mouseMoved:(NSEvent *)event {
    if (_pressed >= 0) return;
    NSPoint point = [self point:event];
    if (_peek && !NSPointInRect(point, self.interactiveRect)) [self resetInteraction];
    [self setHover:[self indexAt:point]];
}

- (void)mouseEntered:(NSEvent *)event { [self mouseMoved:event]; }
- (void)mouseExited:(NSEvent *)event {
    if (_pressed >= 0) return;
    if (_peek) [self resetInteraction];
    [self setHover:-1];
}

- (void)scrollWheel:(NSEvent *)event {
    if (self.headingCount * RowHeight <= NSHeight(self.listRect)) {
        [self.superview scrollWheel:event];
        return;
    }
    CGFloat delta = event.scrollingDeltaY * (event.hasPreciseScrollingDeltas ? 1 : RowHeight);
    [self scrollTo:_offset - delta];
    [self mouseMoved:event];
}

- (void)mouseDown:(NSEvent *)event {
    NSPoint point = [self point:event];
    _pressed = [self indexAt:point];
    _downY = point.y;
    _dragging = NO;
}

- (void)mouseDragged:(NSEvent *)event {
    NSPoint point = [self point:event];
    if (_pressed < 0 || (!_dragging && fabs(point.y - _downY) < 4)) return;
    _dragging = YES;
    [self setHover:-1];
    NSRect list = self.listRect;
    if (point.y < NSMinY(list) + 5) [self scrollTo:_offset - RowHeight];
    if (point.y > NSMaxY(list) - 5) [self scrollTo:_offset + RowHeight];
    NSInteger i = [self indexAt:NSMakePoint(NSMidX(list), MAX(NSMinY(list), MIN(NSMaxY(list) - 1, point.y)))];
    if (i >= 0 && i != _currentIndex) [self activateHeadingAtIndex:i];
}

- (void)mouseUp:(NSEvent *)event {
    NSInteger index = [self indexAt:[self point:event]];
    if (!_dragging && index == _pressed && index >= 0) [self activateHeadingAtIndex:index];
    _pressed = -1;
    _dragging = NO;
    [self mouseMoved:event];
}

- (void)activateHeadingAtIndex:(NSInteger)index {
    if (!self.available || index < 0 || index >= self.headingCount) return;
    self.currentIndex = index;
    if (!_dragging && _mode == 0 && !_peek) {
        _peek = YES;
        [self refreshPanel];
    }
    if (_onJump) _onJump(index);
    if (!_dragging) [self.window makeFirstResponder:self];
}

- (BOOL)acceptsFirstResponder { return self.available; }
- (void)keyDown:(NSEvent *)event {
    if (!self.available) { [super keyDown:event]; return; }
    NSInteger index = _currentIndex;
    switch (event.keyCode) {
        case 126: --index; break;
        case 125: ++index; break;
        case 115: index = 0; break;
        case 119: index = self.headingCount - 1; break;
        case 116: index -= MAX(1, floor(NSHeight(self.listRect) / RowHeight)); break;
        case 121: index += MAX(1, floor(NSHeight(self.listRect) / RowHeight)); break;
        case 36: case 49: break;
        case 53:
            if (_peek) [self resetInteraction];
            [self.window makeFirstResponder:self.nextKeyView];
            return;
        default: [super keyDown:event]; return;
    }
    [self activateHeadingAtIndex:MAX(0, MIN(self.headingCount - 1, index))];
}

- (BOOL)isAccessibilityElement { return self.available; }
- (NSString *)accessibilityLabel { return @"文档大纲"; }
- (NSString *)accessibilityRole { return NSAccessibilityGroupRole; }
- (NSString *)accessibilityValue { return _currentIndex < 0 ? @"" : _titles[_currentIndex]; }
@end
