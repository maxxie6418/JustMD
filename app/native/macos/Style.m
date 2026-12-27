#import "FindBar.h"
#import "Style.h"
#import "Instant.h"
#import "Core.h"
#import "Markup.h"

static NSAttributedStringKey const JMDQuoteInk = @"JMDQuoteInk";

@implementation JMDTextView {
    NSTrackingArea *_rowTracking;
    NSRect _hoveredRow;
}

// Keep the existing line endings in the document. Convert only inserted
// text, never the surrounding text, marked text or an undo replacement.
- (void)insertText:(id)value replacementRange:(NSRange)replacement {
    if (self.editable && self.sourceLineBreak && !self.hasMarkedText) {
        NSString *s = [value isKindOfClass:NSAttributedString.class] ? [value string] : value;
        if ([s isKindOfClass:NSString.class] && ([s containsString:@"\n"] || [s containsString:@"\r"])) {
            s = [s stringByReplacingOccurrencesOfString:@"\r\n" withString:@"\n"];
            s = [s stringByReplacingOccurrencesOfString:@"\r" withString:@"\n"];
            value = [s stringByReplacingOccurrencesOfString:@"\n" withString:self.sourceLineBreak];
        }
    }
    [super insertText:value replacementRange:replacement];
}
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    NSEventModifierFlags keys = event.modifierFlags & (NSEventModifierFlagCommand | NSEventModifierFlagShift |
        NSEventModifierFlagControl | NSEventModifierFlagOption);
    if (keys == NSEventModifierFlagCommand && [event.charactersIgnoringModifiers isEqual:@"\r"] &&
        self.window.firstResponder == self && [_instantLayout toggleSelectedTask]) return YES;
    return [super performKeyEquivalent:event];
}
- (void)insertNewline:(id)sender {
    if (self.editable && self.sourceLineBreak && !self.hasMarkedText)
        [self insertText:self.sourceLineBreak replacementRange:NSMakeRange(NSNotFound,0)];
    else [super insertNewline:sender];
}
- (void)paste:(id)sender {
    if (self.editable && self.sourceLineBreak) {
        NSString *s = [NSPasteboard.generalPasteboard stringForType:NSPasteboardTypeString];
        if (s) {
            [self breakUndoCoalescing];
            [self insertText:s replacementRange:NSMakeRange(NSNotFound,0)];
            [self breakUndoCoalescing];
        } else NSBeep();
    } else [super paste:sender];
}

// AppKit can also send these actions through the text view's contextual menu.
- (void)performTextFinderAction:(id)sender {
    if (!_onFind) { [super performTextFinderAction:sender]; return; }
    NSMenuItem *command = [NSMenuItem new];
    switch ([sender tag]) {
        case NSTextFinderActionNextMatch: command.tag = 1; break;
        case NSTextFinderActionPreviousMatch: command.tag = -1; break;
        case NSTextFinderActionShowFindInterface: break;
        case NSTextFinderActionHideFindInterface: [_documentFind dismiss]; return;
        default: [super performTextFinderAction:sender]; return;
    }
    _onFind(command);
}

- (void)setMarkup:(JMDMarkup *)markup {
    _markup = markup;
    [self setHoveredRow:NSZeroRect];
}

- (NSUInteger)layoutManager:(NSLayoutManager *)manager shouldGenerateGlyphs:(const CGGlyph *)glyphs
                 properties:(const NSGlyphProperty *)props characterIndexes:(const NSUInteger *)indexes
                       font:(NSFont *)font forGlyphRange:(NSRange)range {
    return [_instantLayout generate:manager glyphs:glyphs properties:props indexes:indexes font:font range:range];
}

// Prefer the gap between two options over splitting a short CJK label.
- (BOOL)layoutManager:(NSLayoutManager *)manager shouldBreakLineByWordBeforeCharacterAtIndex:(NSUInteger)index {
    if (!self.markup.tables.count || !index || index >= manager.textStorage.length) return YES;
    NSRange token;
    return ![manager.textStorage attribute:JMDTableTag atIndex:index effectiveRange:&token] || token.location == index;
}

- (NSRect)tableIconAt:(NSUInteger)index {
    NSLayoutManager *layout = self.layoutManager;
    NSUInteger glyph = [layout glyphIndexForCharacterAtIndex:index];
    NSRect line = [layout lineFragmentRectForGlyphAtIndex:glyph effectiveRange:NULL];
    NSPoint origin = self.textContainerOrigin;
    return NSMakeRect(origin.x+NSMinX(line)-26,origin.y+NSMidY(line)-10,20,20);
}

- (void)drawTableRows:(NSRange)visible {
    JMDStyle *style = self.markup.style;
    NSColor *card = [style.background blendedColorWithFraction:.04 ofColor:style.foreground];
    [self.textStorage enumerateAttribute:JMDInlineTable inRange:visible options:0
        usingBlock:^(JMDTable *table, NSRange range, BOOL *stop) {
            if (!table) return;
            // A narrow redraw may begin halfway through a wrapped cell.
            // Take the full height from its block, then skip to the next row.
            for (NSUInteger index = range.location; index < NSMaxRange(range);) {
                NSParagraphStyle *p = [self.textStorage attribute:NSParagraphStyleAttributeName
                    atIndex:index effectiveRange:NULL];
                NSTextTableBlock *block = (NSTextTableBlock *)p.textBlocks.firstObject;
                if (![block isKindOfClass:NSTextTableBlock.class]) break;
                NSUInteger glyph = [self.layoutManager glyphIndexForCharacterAtIndex:index];
                NSRect cell = [self.layoutManager boundsRectForTextBlock:block atIndex:glyph effectiveRange:NULL];
                if (!NSIsEmptyRect(cell))
                    [self drawTable:table row:block.startingRow bounds:cell card:card];
                NSUInteger end = (block.startingRow+1)*table.columns;
                if (!end || end > table.cells.count) break;
                NSUInteger next = NSMaxRange(table.cells[end-1].rangeValue);
                if (next <= index) break;
                index = next;
            }
        }];
}

- (void)drawTable:(JMDTable *)table row:(NSUInteger)rowIndex bounds:(NSRect)cell card:(NSColor *)card {
    JMDStyle *style = self.markup.style;
    BOOL head = rowIndex == 0, enhanced = table.enhanced;
    BOOL last = (rowIndex+1)*table.columns == table.cells.count;
    // TextKit can give two neighbours a shared half-point edge.
    // Snap that edge once so the next card never covers a rule.
    CGFloat y = round(self.textContainerOrigin.y+NSMinY(cell));
    CGFloat bottom = round(self.textContainerOrigin.y+NSMaxY(cell));
    NSRect row = NSMakeRect(self.textContainerOrigin.x,y,self.textContainer.containerSize.width,bottom-y);
    if (enhanced && style.dark) {
        [NSGraphicsContext saveGraphicsState];
        NSRectClip(row);
        NSRect fill = NSInsetRect(row,0,-8);
        if (head) { fill.origin.y += 8; fill.size.height -= 8; }
        if (last) fill.size.height -= 8;
        [card setFill];
        [[NSBezierPath bezierPathWithRoundedRect:fill xRadius:8 yRadius:8] fill];
        [NSGraphicsContext restoreGraphicsState];
    }
    NSColor *rule = enhanced ? [style.foreground colorWithAlphaComponent:head ? .19 : .085] : style.separator;
    [rule setFill];
    BOOL topRule = head && !enhanced, bottomRule = !last || !enhanced;
    if (topRule)
        NSRectFillUsingOperation(NSMakeRect(row.origin.x,row.origin.y,row.size.width,1),NSCompositingOperationSourceOver);
    if (bottomRule)
        NSRectFillUsingOperation(NSMakeRect(row.origin.x,NSMaxY(row)-1,row.size.width,1),NSCompositingOperationSourceOver);
    // TextKit rounds header and body padding independently. Share one
    // x position per boundary so a rule stays straight across rows.
    [[style.foreground colorWithAlphaComponent:head ? .12 : (style.dark ? .10 : .065)] setFill];
    for (NSNumber *stop in table.dividers) {
        CGFloat x = round(NSMinX(row)+NSWidth(row)*stop.doubleValue);
        NSRectFillUsingOperation(NSMakeRect(x,y+topRule,1,NSHeight(row)-topRule-bottomRule),
                                 NSCompositingOperationSourceOver);
    }
}

- (void)drawTableIcons:(NSRange)visible {
    [self.textStorage enumerateAttribute:JMDTableIcon inRange:visible options:0
        usingBlock:^(NSString *icon, NSRange range, BOOL *stop) {
            if (!icon) return;
            NSRect frame = [self tableIconAt:range.location];
            BOOL link = [icon isEqual:@"link"];
            if (link && ![self.textStorage attribute:NSLinkAttributeName atIndex:range.location effectiveRange:NULL]) return;
            NSColor *color = link ? self.markup.style.accent : [self.markup.style.secondary colorWithAlphaComponent:.55];
            if (link) {
                // The prototype uses an open corner and an outward arrow.
                [color setStroke];
                NSBezierPath *path = [NSBezierPath bezierPath];
                NSPoint a = NSMakePoint(floor(frame.origin.x)+4.5,floor(frame.origin.y)+4.5);
                [path moveToPoint:NSMakePoint(a.x+5,a.y+2)];
                [path relativeLineToPoint:NSMakePoint(-5,0)];
                [path relativeLineToPoint:NSMakePoint(0,9)];
                [path relativeLineToPoint:NSMakePoint(9,0)];
                [path relativeLineToPoint:NSMakePoint(0,-5)];
                [path moveToPoint:NSMakePoint(a.x+5,a.y+6)];
                [path lineToPoint:NSMakePoint(a.x+11,a.y)];
                [path relativeLineToPoint:NSMakePoint(-4,0)];
                [path moveToPoint:NSMakePoint(a.x+11,a.y)];
                [path relativeLineToPoint:NSMakePoint(0,4)];
                [path stroke];
            } else {
                NSFont *text = [self.textStorage attribute:NSFontAttributeName atIndex:range.location effectiveRange:NULL];
                NSDictionary *attrs = @{NSFontAttributeName:[NSFont monospacedSystemFontOfSize:text.pointSize
                    weight:NSFontWeightRegular], NSForegroundColorAttributeName:color};
                NSSize size = [icon sizeWithAttributes:attrs];
                [icon drawAtPoint:NSMakePoint(round(NSMaxX(frame)-size.width),round(NSMidY(frame)-size.height/2))
                  withAttributes:attrs];
            }
        }];
}

- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (!_rowTracking) {
        _rowTracking = [[NSTrackingArea alloc] initWithRect:NSZeroRect options:NSTrackingMouseMoved |
            NSTrackingMouseEnteredAndExited | NSTrackingActiveInKeyWindow | NSTrackingInVisibleRect owner:self userInfo:nil];
        [self addTrackingArea:_rowTracking];
    }
}

- (void)setHoveredRow:(NSRect)row {
    if (NSEqualRects(row,_hoveredRow)) return;
    [self setNeedsDisplayInRect:_hoveredRow];
    _hoveredRow = row;
    [self setNeedsDisplayInRect:row];
}

- (void)mouseExited:(NSEvent *)event {
    [self setHoveredRow:NSZeroRect];
    [super mouseExited:event];
}

- (void)mouseMoved:(NSEvent *)event {
    [super mouseMoved:event];
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    NSUInteger index = self.markup.tables.count ? [self characterAtPoint:p] : NSNotFound;
    NSRect row = NSZeroRect;
    if (index < self.string.length) {
        NSParagraphStyle *para = [self.textStorage attribute:NSParagraphStyleAttributeName atIndex:index effectiveRange:NULL];
        NSTextTableBlock *block = (NSTextTableBlock *)para.textBlocks.firstObject;
        if ([block isKindOfClass:NSTextTableBlock.class] && block.startingRow > 0) {
            NSUInteger glyph = [self.layoutManager glyphIndexForCharacterAtIndex:index];
            NSRect cell = [self.layoutManager boundsRectForTextBlock:block atIndex:glyph effectiveRange:NULL];
            NSRect box = NSMakeRect(self.textContainerOrigin.x, self.textContainerOrigin.y+NSMinY(cell),
                                    self.textContainer.containerSize.width,NSHeight(cell));
            if (NSPointInRect(p,box)) row = box;
        }
    }
    [self setHoveredRow:row];
}

- (void)drawRect:(NSRect)rect {
    [self drawCodeInRect:rect];
    if (!self.string.length) { [super drawRect:rect]; return; }
    NSPoint origin = self.textContainerOrigin;
    NSLayoutManager *layout = self.layoutManager;
    // Include cell padding when a redraw touches only the edge of a row.
    NSRect band = NSMakeRect(0,rect.origin.y-origin.y,self.textContainer.containerSize.width,rect.size.height);
    if (self.markup.tables.count) band = NSInsetRect(band,0,-16);
    NSRange glyphs = [layout glyphRangeForBoundingRect:band inTextContainer:self.textContainer];
    NSRange visible = [layout characterRangeForGlyphRange:glyphs actualGlyphRange:NULL];
    if (self.markup.tables.count) {
        [self drawTableRows:visible];
        if (NSIntersectsRect(rect,_hoveredRow)) {
            [[self.markup.style.foreground colorWithAlphaComponent:.025] setFill];
            NSRectFillUsingOperation(_hoveredRow,NSCompositingOperationSourceOver);
        }
        [self.textStorage enumerateAttribute:JMDTableTag inRange:visible options:0
            usingBlock:^(NSColor *tag, NSRange range, BOOL *stop) {
                if (!tag) return;
                [tag setFill];
                NSRange run = [layout glyphRangeForCharacterRange:range actualCharacterRange:NULL];
                NSFont *font = [self.textStorage attribute:NSFontAttributeName atIndex:range.location effectiveRange:NULL];
                [layout enumerateLineFragmentsForGlyphRange:run usingBlock:^(NSRect line,NSRect used,
                    NSTextContainer *container,NSRange lineGlyphs,BOOL *end) {
                        NSRange part = NSIntersectionRange(run,lineGlyphs);
                        if (!part.length) return;
                        NSRect box = [layout boundingRectForGlyphRange:part inTextContainer:container];
                        // The line box includes leading above short tags. Center
                        // their background on the type, even beside tall math.
                        CGFloat baseline = NSMinY(line) + [layout locationForGlyphAtIndex:part.location].y;
                        box.size.height = MIN(line.size.height,ceil(font.pointSize+8));
                        box.origin.y = round(baseline-font.pointSize*.36-box.size.height/2)-1;
                        box = NSOffsetRect(NSInsetRect(box,-8,0),origin.x,origin.y);
                        [[NSBezierPath bezierPathWithRoundedRect:box xRadius:5 yRadius:5] fill];
                    }];
            }];
    }
    [_documentFind highlight:visible];
    [super drawRect:rect];
    if (self.markup.tables.count) [self drawTableIcons:visible];
    // Decorate only visible quote lines without inserting extra characters.
    [self.textStorage enumerateAttribute:JMDQuoteInk inRange:visible options:0
        usingBlock:^(NSColor *ink, NSRange range, BOOL *stop) {
            if (!ink) return;
            NSRange lines = [layout glyphRangeForCharacterRange:range actualCharacterRange:NULL];
            NSRect bounds = [layout boundingRectForGlyphRange:lines inTextContainer:self.textContainer];
            if (self.instantLayout && lines.length) {
                // A folded '>' at the line start can contribute the end
                // position of the preceding blank line to the bounding box.
                NSUInteger start = lines.location;
                while (start < NSMaxRange(lines) && ([layout propertyForGlyphAtIndex:start] & NSGlyphPropertyNull))
                    start++;
                if (start == NSMaxRange(lines)) return;
                NSRect first = [layout lineFragmentUsedRectForGlyphAtIndex:start effectiveRange:NULL];
                NSRect last = [layout lineFragmentUsedRectForGlyphAtIndex:NSMaxRange(lines)-1 effectiveRange:NULL];
                bounds = NSUnionRect(first,last);
            }
            [ink setFill];
            NSRectFill(NSMakeRect(origin.x,origin.y+NSMinY(bounds),3,NSHeight(bounds)));
        }];
}

- (BOOL)writeSelectionToPasteboard:(NSPasteboard *)board types:(NSArray<NSPasteboardType> *)types {
    // NSTextView can still advertise the legacy string type for plain text.
    if (self.markup && self.selectedRange.length && ([types containsObject:NSPasteboardTypeString] ||
        [types containsObject:@"NSStringPboardType"])) {
        NSString *text = [self.markup plainText:self.string range:self.selectedRange];
        return [board setString:text forType:NSPasteboardTypeString];
    }
    return [super writeSelectionToPasteboard:board types:types];
}

- (NSUInteger)characterAtPoint:(NSPoint)point {
    NSUInteger glyph = [self.layoutManager glyphIndexForPoint:
        NSMakePoint(point.x-self.textContainerOrigin.x,point.y-self.textContainerOrigin.y)
        inTextContainer:self.textContainer];
    if (glyph < self.layoutManager.numberOfGlyphs) return [self.layoutManager characterIndexForGlyphAtIndex:glyph];
    return [self characterIndexForInsertionAtPoint:point];
}
- (BOOL)activateLinkAt:(NSUInteger)position {
    if (position >= self.string.length || !self.markup) return NO;
    id link = [self.textStorage attribute:NSLinkAttributeName atIndex:position effectiveRange:NULL];
    return link && [self.delegate respondsToSelector:@selector(textView:clickedOnLink:atIndex:)] &&
        [self.delegate textView:self clickedOnLink:link atIndex:position];
}
- (void)expandTable:(JMDTable *)table {
    JMDTableViewer *viewer = [self.markup viewerForTable:table text:self.string];
    __weak JMDTextView *view = self;
    __weak JMDMarkup *owner = self.markup;
    viewer.openLinkAt = ^(NSUInteger position) {
        if (owner && owner == view.markup) [view activateLinkAt:position];
    };
    [viewer showInWindow:self.window];
}
- (void)expandFromMenu:(NSMenuItem *)item { [self expandTable:item.representedObject]; }
- (void)mouseDown:(NSEvent *)event {
    NSPoint point = [self convertPoint:event.locationInWindow fromView:nil];
    if (event.clickCount == 1 && [_instantLayout toggleTaskAtPoint:point]) return;
    if (self.markup && self.string.length) {
        if (self.markup.tables.count) {
            NSUInteger pos = [self characterAtPoint:NSMakePoint(point.x+26,point.y)];
            if (pos < self.string.length) {
                NSRange cell;
                NSParagraphStyle *para = [self.textStorage attribute:NSParagraphStyleAttributeName atIndex:pos
                    longestEffectiveRange:&cell inRange:NSMakeRange(0,self.string.length)];
                if (para.textBlocks.count && [[self.textStorage attribute:JMDTableIcon atIndex:cell.location
                    effectiveRange:NULL] isEqual:@"link"] && NSPointInRect(point,[self tableIconAt:cell.location])
                    && [self activateLinkAt:cell.location]) return;
            }
        }
        if (event.clickCount == 2) {
            NSUInteger index = [self characterAtPoint:point];
            for (JMDTable *table in self.markup.tables) {
                if (table.cells.count < table.columns) continue;
                NSRange header = NSUnionRange(table.cells.firstObject.rangeValue,table.cells[table.columns-1].rangeValue);
                if (NSLocationInRange(index,header)) {
                    [self expandTable:table];
                    return;
                }
            }
        }
        NSRange nearby = [self.layoutManager glyphRangeForBoundingRect:
            NSMakeRect(0,point.y-self.textContainerOrigin.y-4,NSWidth(self.bounds),54)
            inTextContainer:self.textContainer];
        NSRange visible = [self.layoutManager characterRangeForGlyphRange:nearby actualGlyphRange:NULL];
        for (JMDCodeBlock *block in self.markup.blocks) {
            if (block.range.location > NSMaxRange(visible)) break;
            if (NSLocationInRange(block.range.location,visible) && NSPointInRect(point,[self copyRectFor:block])) {
                [self copyCodeAt:block.range.location to:NSPasteboard.generalPasteboard];
                return;
            }
        }
    }
    [super mouseDown:event];
}
- (void)copyItem:(NSMenuItem *)sender {
    [NSPasteboard.generalPasteboard clearContents];
    [NSPasteboard.generalPasteboard setString:sender.representedObject forType:NSPasteboardTypeString];
}
- (void)editHere:(NSMenuItem *)item {
    if (self.markup && _onInstant) _onInstant([item.representedObject rangeValue]);
}
- (NSMenu *)menuForEvent:(NSEvent *)event {
    if (!self.markup || !self.string.length) return [super menuForEvent:event];
    NSPoint point = [self convertPoint:event.locationInWindow fromView:nil];
    NSUInteger index = [self characterAtPoint:point];
    NSString *address = [self.markup linkAt:index];
    JMDCodeBlock *block = [self.markup blockAt:index];
    JMDFigure *figure = [self.markup figureAt:index];
    NSMenu *menu = address || figure ? [NSMenu new] : [[super menuForEvent:event] copy];
    if (!menu) menu = [NSMenu new];
    NSString *label = address ? @"拷贝链接地址" : block ? @"拷贝代码块" : nil;
    NSString *content = address ?: block.source;
    if (figure) {
        label = figure.kind == JMDMermaid ? @"拷贝 Mermaid 源码" : @"拷贝 LaTeX 公式";
        content = figure.source;
    }
    if ((address || figure) && self.selectedRange.length)
        [menu addItemWithTitle:@"拷贝" action:@selector(copy:) keyEquivalent:@""].target = self;
    for (JMDTable *table in self.markup.tables) {
        NSRange range = NSUnionRange(table.cells.firstObject.rangeValue, table.cells.lastObject.rangeValue);
        if (!NSLocationInRange(index,range)) continue;
        NSMenuItem *expand = [menu insertItemWithTitle:@"展开表格…" action:@selector(expandFromMenu:) keyEquivalent:@"" atIndex:0];
        expand.target = self;
        expand.representedObject = table;
        NSMenuItem *copy = [menu insertItemWithTitle:@"拷贝整张表格" action:@selector(copyItem:) keyEquivalent:@"" atIndex:1];
        copy.target = self;
        copy.representedObject = [self.markup plainText:self.string range:range];
        break;
    }
    if (label) {
        NSMenuItem *item = [menu insertItemWithTitle:label action:@selector(copyItem:) keyEquivalent:@"" atIndex:0];
        item.target = self;
        item.representedObject = content;
    }
    if (_onInstant) {
        NSUInteger caret = [self characterIndexForInsertionAtPoint:point];
        NSRange target = NSLocationInRange(index,self.selectedRange) ? self.selectedRange : NSMakeRange(caret,0);
        NSMenuItem *edit = [menu insertItemWithTitle:@"在此即时编辑" action:@selector(editHere:) keyEquivalent:@"" atIndex:0];
        edit.target = self;
        edit.representedObject = [NSValue valueWithRange:target];
    }
    return menu;
}
@end

static NSColor *rgb(uint32_t value) {
    return [NSColor colorWithSRGBRed:(value >> 16) / 255.0 green:((value >> 8) & 255) / 255.0
                               blue:(value & 255) / 255.0 alpha:1];
}

static void addName(void *context, const uint8_t *bytes, size_t length) {
    [(__bridge NSMutableArray *)context addObject:[[NSString alloc] initWithBytes:bytes
        length:length encoding:NSUTF8StringEncoding]];
}

@implementation JMDStyle
+ (NSArray<NSString *> *)names {
    static NSArray *names;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        NSMutableArray *list = [NSMutableArray array];
        jmd_theme_names((__bridge void *)list, addName);
        names = list.copy;
    });
    return names;
}
+ (NSImage *)swatch:(NSInteger)theme {
    if (!theme) return [NSImage imageWithSystemSymbolName:@"circle.lefthalf.filled" accessibilityDescription:nil];
    JMDPalette palette = jmd_palette(theme, false);
    return [NSImage imageWithSize:NSMakeSize(18, 18) flipped:NO drawingHandler:^BOOL(NSRect rect) {
        NSBezierPath *disc = [NSBezierPath bezierPathWithOvalInRect:NSInsetRect(rect, 1, 1)];
        [rgb(palette.background) setFill];
        [disc fill];
        [rgb(palette.separator) setStroke];
        [disc stroke];
        [rgb(palette.accent) setFill];
        [[NSBezierPath bezierPathWithOvalInRect:NSInsetRect(rect, 6, 6)] fill];
        return YES;
    }];
}

- (instancetype)initWithDefaults:(NSUserDefaults *)defaults {
    if ((self = [super init])) {
        _theme = [defaults integerForKey:@"palette"];
        _fontSize = MIN(32, MAX(12, [defaults integerForKey:@"fontSize"] ?: 16));
        _family = [defaults integerForKey:@"family"];
        _lineHeight = MIN(220, MAX(120, [defaults integerForKey:@"lineHeight"] ?: 165));
        _paragraph = MIN(30, MAX(0, [[defaults objectForKey:@"paragraph"] ?: @9 integerValue]));
        BOOL systemDark = [[NSApp.effectiveAppearance bestMatchFromAppearancesWithNames:
            @[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]] isEqual:NSAppearanceNameDarkAqua];
        JMDPalette colors = jmd_palette(_theme, systemDark);
        _dark = colors.background < colors.foreground;
        _foreground = rgb(colors.foreground);
        _background = rgb(colors.background);
        _secondary = rgb(colors.secondary);
        _accent = rgb(colors.accent);
        _chrome = rgb(colors.chrome);
        _separator = rgb(colors.separator);
        _desk = rgb(colors.desk);
    }
    return self;
}

- (NSDictionary *)attributes:(uint32_t)flags {
    unsigned heading = flags & 7;
    BOOL code = flags & 32, strong = heading || (flags & 8);
    const CGFloat sizes[] = {1, 1.94, 1.5, 1.25, 1.125, 1, .95};
    CGFloat size = round(_fontSize * (code ? .89 : sizes[heading]));
    NSFontWeight weight = strong ? NSFontWeightBold : NSFontWeightRegular;
    NSFont *font = [NSFont systemFontOfSize:size weight:weight];
    if (code || _family == 3) {
        font = [NSFont monospacedSystemFontOfSize:size weight:weight];
    } else if (_family == 2 || (_family == 0 && _theme == 4)) {
        font = [NSFont fontWithName:strong ? @"Songti SC Bold" : @"Songti SC" size:size] ?: font;
    }
    NSMutableParagraphStyle *p = [NSMutableParagraphStyle new];
    p.minimumLineHeight = size * (heading ? 1.3 : _lineHeight / 100.0);
    p.paragraphSpacingBefore = heading > 1 ? 14 : 0;
    p.paragraphSpacing = heading == 1 ? _paragraph + 9 : code ? 2 : _paragraph;
    if (flags & 64) p.firstLineHeadIndent = p.headIndent = 18;
    unsigned depth = (flags >> 12) & 15;
    if (depth && !(flags & 512)) {
        p.firstLineHeadIndent += MIN(depth-1, 8)*18;
        p.headIndent = p.firstLineHeadIndent + 19;
        p.paragraphSpacing = MIN(5, _paragraph);
    }
    NSColor *color = flags & 128 ? _accent : flags & 64 ? _secondary : _foreground;
    NSMutableDictionary *attributes = [@{NSFontAttributeName:font, NSParagraphStyleAttributeName:p,
        NSForegroundColorAttributeName:color, NSObliquenessAttributeName:@(flags & 16 ? .2 : 0)} mutableCopy];
    if (code && !(flags & 512)) attributes[NSBackgroundColorAttributeName] = _chrome;
    if (flags & 256) attributes[NSStrikethroughStyleAttributeName] = @(NSUnderlineStyleSingle);
    if (flags & 64) attributes[JMDQuoteInk] = _accent;
    return attributes;
}

- (NSDictionary *)sourceAttributes {
    NSMutableParagraphStyle *p = [NSMutableParagraphStyle new];
    p.minimumLineHeight = (_fontSize - 1) * _lineHeight / 100.0;
    return @{NSFontAttributeName:[NSFont monospacedSystemFontOfSize:_fontSize - 1 weight:NSFontWeightRegular],
             NSParagraphStyleAttributeName:p, NSForegroundColorAttributeName:_foreground};
}
@end
