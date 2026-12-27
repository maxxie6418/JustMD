#import "Instant.h"
#import "Core.h"
#import <CoreText/CoreText.h>

// Character offsets always address the original text, including hidden
// punctuation, CRLF and surrogate pairs. Never splice rendered text back in.
typedef struct {
    NSRange range;
    uint32_t flags;
} JMDRun;

enum { JMDSpacer = 1 << 24 };
static NSAttributedStringKey const syntax = @"JMDInstantSyntax";

static void appendRun(void *ctx, size_t start, size_t length, uint32_t flags) {
    JMDRun run = {NSMakeRange(start,length),flags};
    [(__bridge NSMutableData *)ctx appendBytes:&run length:sizeof(run)];
}

static NSData *parse(NSString *snapshot) {
    NSData *utf8 = [snapshot dataUsingEncoding:NSUTF8StringEncoding];
    NSMutableData *runs = [NSMutableData new];
    if (utf8.length) jmd_instant((JMDBytes){utf8.bytes,utf8.length},(__bridge void *)runs,appendRun);
    return runs;
}

@implementation JMDInstantLayout {
    __weak JMDTextView *_view;
    JMDStyle *_style;
    NSMutableDictionary<NSNumber *,NSDictionary *> *_styles;
    NSRange _focus;
    NSUInteger _version;
    BOOL _scheduled, _applying;
}

- (instancetype)initWithView:(JMDTextView *)view style:(JMDStyle *)style {
    if ((self = [super init])) {
        _view = view;
        _style = style;
        _styles = [NSMutableDictionary new];
        _focus = NSMakeRange(NSNotFound,0);
    }
    return self;
}

- (NSDictionary *)attributes:(uint32_t)flags {
    NSDictionary *cached = _styles[@(flags)];
    if (cached) return cached;
    NSMutableDictionary *attributes = [[_style attributes:flags] mutableCopy];
    // Blank lines already occupy space in the editable source. Keep the
    // reader's type scale, without adding its full paragraph gaps again.
    NSMutableParagraphStyle *p = [attributes[NSParagraphStyleAttributeName] mutableCopy];
    p.paragraphSpacingBefore = (flags & 7) > 1 ? 5 : 0;
    p.paragraphSpacing = 0;
    if (flags == JMDSpacer) {
        CGFloat gap = MAX(7,_style.paragraph+2);
        p.minimumLineHeight = p.maximumLineHeight = gap;
    }
    attributes[NSParagraphStyleAttributeName] = p;
    if (flags & JMD_TASK_MARKER) {
        NSFont *symbols = [NSFont fontWithName:@"Apple Symbols" size:round(_style.fontSize*1.2)];
        if (symbols) attributes[NSFontAttributeName] = symbols;
    }
    if (flags & JMD_MARKER) {
        attributes[NSForegroundColorAttributeName] = _style.secondary;
        [attributes removeObjectForKey:NSBackgroundColorAttributeName];
        [attributes removeObjectForKey:NSStrikethroughStyleAttributeName];
    }
    attributes[syntax] = @(flags);
    _styles[@(flags)] = attributes;
    return attributes;
}

// TextKit carries our run attributes along with inserted/deleted text.
// Change only differing runs, without an attributed-string replacement that
// would reset typing, the undo stack, selection or scroll position.
- (void)paint:(NSTextStorage *)storage range:(NSRange)range flags:(uint32_t)flags {
    NSUInteger end = NSMaxRange(range);
    for (NSUInteger pos = range.location; pos < end;) {
        NSRange existing;
        NSNumber *old = [storage attribute:syntax atIndex:pos effectiveRange:&existing];
        NSUInteger stop = MIN(end,NSMaxRange(existing));
        if (!old || old.unsignedIntValue != flags)
            [storage setAttributes:[self attributes:flags] range:NSMakeRange(pos,stop-pos)];
        pos = stop;
    }
}

// Keep real line breaks for editing, but let an empty separator line
// contribute the reader's paragraph gap instead of another full text row.
- (void)body:(NSTextStorage *)storage from:(NSUInteger)start to:(NSUInteger)end {
    NSString *text = storage.string;
    NSUInteger scan = start;
    while (scan < end) {
        NSRange found = [text rangeOfCharacterFromSet:NSCharacterSet.newlineCharacterSet
            options:0 range:NSMakeRange(scan,end-scan)];
        if (found.location == NSNotFound) break;
        NSUInteger index = found.location;
        scan = index+1;
        if ([text characterAtIndex:index] == '\r' && scan < end && [text characterAtIndex:scan] == '\n') scan++;
        if (!index || ![NSCharacterSet.newlineCharacterSet characterIsMember:[text characterAtIndex:index-1]]) continue;
        if ([text characterAtIndex:index] == '\n' && [text characterAtIndex:index-1] == '\r') continue;
        [self paint:storage range:NSMakeRange(start,index-start) flags:0];
        [self paint:storage range:NSMakeRange(index,scan-index) flags:JMDSpacer];
        start = scan;
    }
    [self paint:storage range:NSMakeRange(start,end-start) flags:0];
}

- (void)apply:(NSData *)runs {
    JMDTextView *view = _view;
    if (view.instantLayout != self || view.hasMarkedText) return;
    [self selectionChanged];
    _applying = YES;
    NSTextStorage *storage = view.textStorage;
    [storage beginEditing];
    NSUInteger position = 0;
    const JMDRun *items = runs.bytes;
    for (NSUInteger i=0; i<runs.length/sizeof(JMDRun); ++i) {
        JMDRun run = items[i];
        if (run.range.location < position || NSMaxRange(run.range) > storage.length) break;
        [self body:storage from:position to:run.range.location];
        if (run.flags & JMD_BULLET_MARKER) {
            // List indentation can form a separate run in the gap.
            for (NSUInteger j=i+1; j<runs.length/sizeof(JMDRun); j++) {
                NSRange gap = NSMakeRange(NSMaxRange(run.range),items[j].range.location-NSMaxRange(run.range));
                if ([storage.string rangeOfCharacterFromSet:NSCharacterSet.whitespaceCharacterSet.invertedSet
                        options:0 range:gap].location != NSNotFound) break;
                if (items[j].flags & JMD_TASK_MARKER) {
                    run.range.length += gap.length;
                    run.flags = (run.flags & ~JMD_BULLET_MARKER) | JMD_MARKER;
                    i = j-1;
                    break;
                }
            }
        }
        [self paint:storage range:run.range flags:run.flags];
        position = NSMaxRange(run.range);
    }
    [self body:storage from:position to:storage.length];
    [storage endEditing];
    _applying = NO;
}

- (void)refresh {
    JMDTextView *view = _view;
    if (view.hasMarkedText) { [self textChanged]; return; }
    NSDictionary *body = [self attributes:0];
    [view.textStorage setAttributes:body range:NSMakeRange(0,view.string.length)];
    view.typingAttributes = body;
    if (view.string.length < 32768) [self apply:parse(view.string)];
    else [self textChanged];
}

- (void)textChanged {
    ++_version;
    if (_scheduled) return;
    _scheduled = YES;
    __weak JMDInstantLayout *weak = self;
    // At most one parse per editor is in flight. A stale result is never
    // applied to a different edit, tab or input-method composition.
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,60*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
        JMDInstantLayout *owner = weak;
        if (!owner) return;
        JMDTextView *view = owner->_view;
        if (view.instantLayout != owner) return;
        if (view.hasMarkedText) {
            owner->_scheduled = NO;
            [owner textChanged];
            return;
        }
        NSString *snapshot = view.string.copy;
        NSUInteger version = owner->_version;
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0),^{
            @autoreleasepool {
                NSData *runs = parse(snapshot);
                dispatch_async(dispatch_get_main_queue(), ^{
                    JMDInstantLayout *current = weak;
                    if (!current) return;
                    current->_scheduled = NO;
                    if (current->_version == version && !current->_view.hasMarkedText)
                        [current apply:runs];
                    else [current textChanged];
                });
            }
        });
    });
}

- (void)invalidate:(NSRange)range {
    JMDTextView *view = _view;
    if (!range.length || range.location >= view.string.length) return;
    range = NSIntersectionRange(range,NSMakeRange(0,view.string.length));
    [view.layoutManager invalidateGlyphsForCharacterRange:range changeInLength:0 actualCharacterRange:NULL];
    [view.layoutManager invalidateLayoutForCharacterRange:range actualCharacterRange:NULL];
    [view.layoutManager invalidateDisplayForCharacterRange:range];
}

- (void)selectionChanged {
    JMDTextView *view = _view;
    if (_applying || view.hasMarkedText || NSMaxRange(view.selectedRange) > view.string.length) return;
    NSRange focus = [view.string lineRangeForRange:view.selectedRange];
    if (NSEqualRanges(_focus,focus)) return;
    NSRange previous = _focus;
    _focus = focus;
    [self invalidate:previous];
    [self invalidate:focus];
}

// Only act on a parser-confirmed checkbox. Never toggle literal brackets
// in code or on stale runs that belong to a previous edit.
- (NSRange)taskOnLine:(NSRange)line {
    JMDTextView *view = _view;
    if (_scheduled) {
        // A command immediately after typing can precede the background parse.
        NSData *runs = parse(view.string);
        const JMDRun *items = runs.bytes;
        for (NSUInteger i=0; i<runs.length/sizeof(JMDRun) && items[i].range.location<NSMaxRange(line); ++i)
            if (items[i].flags & JMD_TASK_MARKER && items[i].range.location >= line.location) return items[i].range;
    } else {
        for (NSUInteger i=line.location; i<NSMaxRange(line);) {
            NSRange run;
            NSNumber *flags = [view.textStorage attribute:syntax atIndex:i effectiveRange:&run];
            if (flags.unsignedIntValue & JMD_TASK_MARKER) return run;
            i = NSMaxRange(run);
        }
    }
    return NSMakeRange(NSNotFound,0);
}
- (BOOL)toggleTask:(NSRange)range {
    JMDTextView *view = _view;
    if (!view.editable || view.hasMarkedText || range.length != 3 || NSMaxRange(range)>view.string.length)
        return NO;
    NSString *token = [view.string substringWithRange:range];
    if (![@[@"[ ]",@"[x]",@"[X]"] containsObject:token]) return NO;
    NSRange selection = view.selectedRange;
    [view breakUndoCoalescing];
    [view insertText:[token isEqual:@"[ ]"] ? @"x" : @" " replacementRange:NSMakeRange(range.location+1,1)];
    [view breakUndoCoalescing];
    view.selectedRange = selection;
    [self invalidate:range];
    return YES;
}

- (BOOL)toggleSelectedTask {
    JMDTextView *view = _view;
    if (view.hasMarkedText || !view.string.length) return NO;
    NSRange line = [view.string lineRangeForRange:NSMakeRange(view.selectedRange.location,0)];
    return [self toggleTask:[self taskOnLine:line]];
}

- (BOOL)toggleTaskAtPoint:(NSPoint)point {
    JMDTextView *view = _view;
    NSLayoutManager *layout = view.layoutManager;
    point.x -= view.textContainerOrigin.x;
    point.y -= view.textContainerOrigin.y;
    NSUInteger glyph = [layout glyphIndexForPoint:point inTextContainer:view.textContainer];
    if (glyph >= layout.numberOfGlyphs) return NO;
    NSUInteger index = [layout characterIndexForGlyphAtIndex:glyph];
    NSRange run;
    NSNumber *flags = [view.textStorage attribute:syntax atIndex:index effectiveRange:&run];
    if (!(flags.unsignedIntValue & JMD_TASK_MARKER)) return NO;
    NSRange glyphs = [layout glyphRangeForCharacterRange:run actualCharacterRange:NULL];
    NSRect box = [layout boundingRectForGlyphRange:glyphs inTextContainer:view.textContainer];
    if (!NSPointInRect(point,box)) return NO;
    if (_scheduled && !NSEqualRanges(run,[self taskOnLine:[view.string lineRangeForRange:run]])) return NO;
    return [self toggleTask:run];
}

// Fold only at glyph generation. The original UTF-16 indices remain valid
// for hit testing, selection, accessibility, copying and native undo.
- (NSUInteger)generate:(NSLayoutManager *)layout glyphs:(const CGGlyph *)glyphs
            properties:(const NSGlyphProperty *)props indexes:(const NSUInteger *)indexes
                  font:(NSFont *)font range:(NSRange)range {
    NSGlyphProperty *changed = NULL;
    CGGlyph *substituted = NULL;
    NSRange run = NSMakeRange(0,0);
    uint32_t flags = 0;
    CGGlyph symbol = 0;
    for (NSUInteger i=0; i<range.length; ++i) {
        NSUInteger pos = indexes[i];
        if (NSLocationInRange(pos,_focus) || pos >= layout.textStorage.length) continue;
        if (!NSLocationInRange(pos,run)) {
            NSNumber *value = [layout.textStorage attribute:syntax atIndex:pos effectiveRange:&run];
            flags = value.unsignedIntValue;
            symbol = 0;
            if (flags & (JMD_TASK_MARKER | JMD_BULLET_MARKER)) {
                unichar c = 0x2022;
                if (flags & JMD_TASK_MARKER) {
                    if (run.length != 3) { flags = 0; continue; }
                    c = [layout.textStorage.string characterAtIndex:run.location+1]==' ' ? 0x2610 : 0x2611;
                }
                CTFontGetGlyphsForCharacters((__bridge CTFontRef)font,&c,&symbol,1);
            }
        }
        if (symbol && pos == run.location) {
            if (!substituted) {
                substituted = malloc(sizeof(*substituted)*range.length);
                if (!substituted) { free(changed); return 0; }
                memcpy(substituted,glyphs,sizeof(*substituted)*range.length);
            }
            substituted[i] = symbol;
        } else if ((flags & JMD_MARKER) || symbol) {
            if (!changed) {
                changed = malloc(sizeof(*changed)*range.length);
                if (!changed) { free(substituted); return 0; }
                memcpy(changed,props,sizeof(*changed)*range.length);
            }
            changed[i] |= NSGlyphPropertyNull;
        }
    }
    if (!changed && !substituted) return 0;
    [layout setGlyphs:substituted ?: glyphs properties:changed ?: props characterIndexes:indexes font:font forGlyphRange:range];
    free(changed);
    free(substituted);
    return range.length;
}
@end
