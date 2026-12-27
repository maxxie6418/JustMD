#import "FindBar.h"

// A checkpoint every 128 hits, or at the next hit after a large gap.
// Both paint and jump stay local, including a rare match in a long file.
enum { Group = 128, Gap = 32768 };
typedef struct { NSUInteger index, position; } Checkpoint;

static Checkpoint preceding(NSData *data, NSUInteger key, BOOL byPosition) {
    const Checkpoint *points = data.bytes;
    NSUInteger lo = 0, hi = data.length / sizeof(Checkpoint);
    while (lo < hi) {
        NSUInteger mid = (lo+hi)/2;
        if ((byPosition ? points[mid].position : points[mid].index) <= key) lo = mid+1;
        else hi = mid;
    }
    return points[lo ? lo-1 : 0];
}

static NSRange match(NSString *text, NSString *query, NSUInteger start, NSUInteger end) {
    return [text rangeOfString:query options:NSCaseInsensitiveSearch | NSLiteralSearch
        range:NSMakeRange(start,end-start)];
}

@implementation JMDFindBar {
    NSView *_field;
    NSTextField *_counter;
    NSButton *_up, *_down, *_close;
    JMDStyle *_style;
    NSOperationQueue *_worker;
    NSUInteger _generation;
    NSInteger _queued;
    NSString *_snapshot, *_query;
    NSData *_index;
}

- (NSButton *)symbol:(NSString *)symbol label:(NSString *)label action:(SEL)action {
    NSButton *button = [NSButton buttonWithImage:[NSImage imageWithSystemSymbolName:symbol accessibilityDescription:label]
        target:self action:action];
    button.bordered = NO;
    button.toolTip = label;
    [self addSubview:button];
    return button;
}
- (instancetype)initWithFrame:(NSRect)frame {
    if ((self = [super initWithFrame:frame])) {
        self.wantsLayer = YES;
        self.layer.borderWidth = 1;
        self.layer.cornerRadius = 10;
        self.layer.shadowRadius = 10;
        self.layer.shadowOpacity = .10;
        self.layer.shadowOffset = CGSizeMake(0,-3);
        _field = [NSView new];
        _field.wantsLayer = YES;
        _field.layer.cornerRadius = 6;
        _field.layer.borderWidth = 1;
        [self addSubview:_field];
        _input = [NSTextField textFieldWithString:@""];
        _input.focusRingType = NSFocusRingTypeNone;
        _input.bordered = _input.bezeled = _input.drawsBackground = NO;
        _input.usesSingleLineMode = YES;
        _input.delegate = self;
        _input.placeholderString = @"查找当前文档";
        [_input setAccessibilityLabel:_input.placeholderString];
        _input.font = [NSFont systemFontOfSize:13];
        [_field addSubview:_input];
        _counter = [NSTextField labelWithString:@""];
        _counter.font = [NSFont monospacedDigitSystemFontOfSize:11 weight:NSFontWeightRegular];
        _counter.alignment = NSTextAlignmentRight;
        [_field addSubview:_counter];
        _up = [self symbol:@"chevron.up" label:@"上一处匹配（⇧回车）" action:@selector(previous:)];
        _down = [self symbol:@"chevron.down" label:@"下一处匹配（回车）" action:@selector(next:)];
        _close = [self symbol:@"xmark" label:@"关闭查找（Esc）" action:@selector(close:)];
        _worker = [NSOperationQueue new];
        _worker.maxConcurrentOperationCount = 1;
        _worker.qualityOfService = NSQualityOfServiceUserInitiated;
        self.hidden = YES;
    }
    return self;
}
- (void)layout {
    [super layout];
    CGFloat width = NSWidth(self.bounds);
    _field.frame = NSMakeRect(6,6,width-106,28);
    CGFloat countWidth = _counter.stringValue.length ? MIN(_counter.intrinsicContentSize.width+5,width-195) : 0;
    _counter.frame = NSMakeRect(NSWidth(_field.frame)-countWidth-7,6,countWidth,16);
    _input.frame = NSMakeRect(7,5,NSWidth(_field.frame)-countWidth-16,18);
    _up.frame = NSMakeRect(width-96,6,28,28);
    _down.frame = NSMakeRect(width-66,6,28,28);
    _close.frame = NSMakeRect(width-34,6,28,28);
}
- (void)updateStyle:(JMDStyle *)style {
    _style = style;
    self.layer.backgroundColor = style.background.CGColor;
    self.layer.borderColor = style.separator.CGColor;
    _field.layer.borderColor = (_input.currentEditor ? [style.accent colorWithAlphaComponent:.55] : style.separator).CGColor;
    _input.textColor = style.foreground;
    _counter.textColor = _up.contentTintColor = _down.contentTintColor = _close.contentTintColor = style.secondary;
}
- (void)controlTextDidBeginEditing:(NSNotification *)note { [self updateStyle:_style]; }
- (void)controlTextDidEndEditing:(NSNotification *)note { _field.layer.borderColor = _style.separator.CGColor; }
- (void)controlTextDidChange:(NSNotification *)note {
    if (![(NSTextView *)_input.currentEditor hasMarkedText]) [self search];
}
- (BOOL)control:(NSControl *)control textView:(NSTextView *)editor doCommandBySelector:(SEL)selector {
    if (editor.hasMarkedText) return NO;
    if (selector == @selector(insertNewline:) || selector == @selector(insertLineBreak:)) {
        [self move:NSApp.currentEvent.modifierFlags & NSEventModifierFlagShift ? -1 : 1];
        return YES;
    }
    if (selector == @selector(cancelOperation:)) { [self dismiss]; return YES; }
    return NO;
}
- (void)previous:(id)sender { [self move:-1]; }
- (void)next:(id)sender { [self move:1]; }
- (void)close:(id)sender { [self dismiss]; }
- (void)open {
    if (self.hidden) {
        NSRange range = _reader.selectedRange;
        if (range.length && range.length <= 512 && NSMaxRange(range) <= _reader.string.length) {
            NSString *s = [_reader.string substringWithRange:range];
            if ([s rangeOfCharacterFromSet:NSCharacterSet.newlineCharacterSet].location == NSNotFound &&
                ![s containsString:@"\uFFFC"] && [s stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet].length)
                _input.stringValue = s;
        }
        self.hidden = NO;
        if (_onVisibilityChange) _onVisibilityChange();
        [self refresh];
    }
    [_input selectText:nil];
    [self updateStyle:_style];
}
- (void)dismiss {
    if (self.hidden) return;
    self.hidden = YES;
    _generation++;
    [_worker cancelAllOperations];
    _snapshot = _query = nil;
    _index = nil;
    _count = _current = 0;
    if (_onVisibilityChange) _onVisibilityChange();
    _reader.needsDisplay = YES;
    [self.window makeFirstResponder:_reader];
}
- (void)refresh {
    if (self.hidden) return;
    _snapshot = _reader.string.copy;
    NSUInteger previous = _current;
    [self search];
    _queued = previous;
}
- (void)search {
    [_worker cancelAllOperations];
    NSUInteger generation = ++_generation;
    NSString *text = _snapshot;
    NSString *query = [_input.stringValue stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    _query = query;
    _index = nil;
    _count = _current = _queued = 0;
    _counter.stringValue = @"";
    _up.enabled = _down.enabled = NO;
    _reader.needsDisplay = self.needsLayout = YES;
    if (!query.length) return;
    __weak JMDFindBar *weak = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,90*NSEC_PER_MSEC),dispatch_get_main_queue(), ^{
        JMDFindBar *bar = weak;
        if (!bar || generation != bar->_generation) return;
        NSBlockOperation *job = [NSBlockOperation new];
        __weak NSBlockOperation *weakJob = job;
        [job addExecutionBlock:^{
            NSMutableData *offsets = [NSMutableData data];
            NSUInteger start = 0, n = 0, checkpoint = 0;
            while (start < text.length) {
                if (!(n%Group) && weakJob.cancelled) return;
                NSRange found = match(text,query,start,text.length);
                if (found.location == NSNotFound || !found.length) break;
                if (n%Group == 0 || found.location-checkpoint >= Gap) {
                    checkpoint = found.location;
                    Checkpoint point = {n,checkpoint};
                    [offsets appendBytes:&point length:sizeof(point)];
                }
                start = NSMaxRange(found);
                n++;
            }
            dispatch_async(dispatch_get_main_queue(), ^{
                JMDFindBar *owner = weak;
                if (!owner || generation != owner->_generation) return;
                owner->_index = offsets;
                owner->_count = n;
                [owner move:owner->_queued];
            });
        }];
        [bar->_worker addOperation:job];
    });
}
- (NSRange)activeRange {
    if (!_count) return NSMakeRange(NSNotFound,0);
    Checkpoint point = preceding(_index,_current,NO);
    NSRange range = match(_snapshot,_query,point.position,_snapshot.length);
    for (NSUInteger i=point.index; i<_current; ++i)
        range = match(_snapshot,_query,NSMaxRange(range),_snapshot.length);
    return range;
}
- (void)move:(NSInteger)direction {
    if (self.hidden) [self open];
    if (!_index) { _queued += direction; return; }
    _up.enabled = _down.enabled = _count > 0;
    if (_count) _current = ((NSInteger)_current + (direction%(NSInteger)_count) + (NSInteger)_count) % (NSInteger)_count;
    _counter.stringValue = [NSString stringWithFormat:@"%lu / %lu",_count ? _current+1 : 0,_count];
    [_input setAccessibilityHelp:_counter.stringValue];
    self.needsLayout = YES;
    _reader.needsDisplay = YES;
    if (!_count) return;
    NSRange range = self.activeRange;
    [_reader scrollRangeToVisible:range];
    NSLayoutManager *layout = _reader.layoutManager;
    NSRange glyphs = [layout glyphRangeForCharacterRange:range actualCharacterRange:NULL];
    NSRect r = [layout boundingRectForGlyphRange:glyphs inTextContainer:_reader.textContainer];
    NSRect bar = [_reader convertRect:self.bounds fromView:self];
    r = NSOffsetRect(r,_reader.textContainerOrigin.x,_reader.textContainerOrigin.y);
    if (NSIntersectsRect(r,bar))
        [_reader scrollPoint:NSMakePoint(0,MAX(0,NSMinY(r)-NSHeight(bar)-16))];
}
// Keep highlights separate from the user's selection and attributed text.
- (void)highlight:(NSRange)visible {
    if (!_count || !visible.length || self.hidden || _snapshot.length != _reader.string.length) return;
    Checkpoint point = preceding(_index,visible.location,YES);
    NSUInteger start = point.position;
    NSUInteger end = MIN(_snapshot.length,NSMaxRange(visible)+_query.length);
    NSPoint origin = _reader.textContainerOrigin;
    NSLayoutManager *layout = _reader.layoutManager;
    for (NSUInteger i=point.index; i<_count && start<NSMaxRange(visible); i++) {
        NSRange range = match(_snapshot,_query,start,end);
        if (range.location == NSNotFound || !range.length || range.location >= NSMaxRange(visible)) break;
        start = NSMaxRange(range);
        NSRange hit = NSIntersectionRange(range,visible);
        if (!hit.length) continue;
        NSRange glyphs = [layout glyphRangeForCharacterRange:hit actualCharacterRange:NULL];
        NSColor *color = i == _current ? [NSColor.systemOrangeColor colorWithAlphaComponent:.51] :
            [NSColor.systemYellowColor colorWithAlphaComponent:_style.dark ? .26 : .35];
        [color setFill];
        [layout enumerateEnclosingRectsForGlyphRange:glyphs withinSelectedGlyphRange:NSMakeRange(NSNotFound,0)
            inTextContainer:_reader.textContainer usingBlock:^(NSRect rect, BOOL *stop) {
                NSRectFillUsingOperation(NSOffsetRect(rect,origin.x,origin.y),NSCompositingOperationSourceOver);
            }];
    }
}
@end
