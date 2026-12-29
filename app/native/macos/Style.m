#import "FindBar.h"
#import "Style.h"
#import "Commands.h"
#import "Instant.h"
#import "Core.h"
#import "Markup.h"
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

static NSAttributedStringKey const JMDQuoteInk = @"JMDQuoteInk";

@implementation JMDTextView {
    NSTrackingArea *_rowTracking;
    NSRect _hoveredRow;
    NSUInteger _continuationLines, _continuationEnd, _markedGap;
    NSRect _continuationCaret;
}

// A click below the document is navigation only. The real selection stays
// at EOF. Commit the gap together with the next insertion as a single edit.
- (BOOL)placeContinuationAtPoint:(NSPoint)point {
    NSUInteger end = self.string.length;
    if (!self.editable || !self.sourceLineBreak.length || self.hasMarkedText || self.cellEditor ||
        !NSEqualRanges(self.selectedRange,NSMakeRange(end,0)) || !NSPointInRect(point,self.visibleRect)) return NO;
    NSPoint origin = self.textContainerOrigin;
    if (point.x < origin.x || point.x >= origin.x+self.textContainer.containerSize.width) return NO;
    NSLayoutManager *layout = self.layoutManager;
    NSFont *font = self.typingAttributes[NSFontAttributeName] ?: self.font ?: [NSFont systemFontOfSize:16];
    NSParagraphStyle *style = self.typingAttributes[NSParagraphStyleAttributeName];
    CGFloat height = MAX(1,MAX(style.minimumLineHeight,[layout defaultLineHeightForFont:font]));
    CGFloat bottom = origin.y+height;
    if (end) {
        [layout ensureLayoutForCharacterRange:NSMakeRange(end-1,1)];
        NSUInteger last = [layout glyphIndexForCharacterAtIndex:end-1];
        NSRect line = [layout lineFragmentRectForGlyphAtIndex:last effectiveRange:NULL];
        bottom = origin.y+NSMaxY(line);
        if ([NSCharacterSet.newlineCharacterSet characterIsMember:[self.string characterAtIndex:end-1]])
            bottom += NSHeight(layout.extraLineFragmentRect) ?: height;
    }
    if (point.y < bottom) return NO;
    [self cancelContinuation];
    _continuationEnd = end;
    _continuationLines = 1+(NSUInteger)floor((point.y-bottom)/height);
    _continuationCaret = NSMakeRect(round(origin.x),round(bottom+(_continuationLines-1)*height),1.5,ceil(height));
    [self updateInsertionPointStateAndRestartTimer:NO];
    [self setNeedsDisplayInRect:self.visibleRect];
    return YES;
}
- (void)cancelContinuation {
    if (!self.hasMarkedText) _markedGap = 0;
    if (!_continuationLines) return;
    _continuationLines = 0;
    [self setNeedsDisplayInRect:_continuationCaret];
    [self updateInsertionPointStateAndRestartTimer:YES];
}
- (BOOL)shouldDrawInsertionPoint {
    return !_continuationLines && [super shouldDrawInsertionPoint];
}
- (BOOL)resignFirstResponder {
    [self cancelContinuation];
    return [super resignFirstResponder];
}
- (void)doCommandBySelector:(SEL)command {
    if (command != @selector(insertNewline:) && command != @selector(paste:)) [self cancelContinuation];
    [super doCommandBySelector:command];
}
- (void)setMarkedText:(id)value selectedRange:(NSRange)selection replacementRange:(NSRange)replacement {
    // The input method owns the real selection. Never prepend virtual
    // characters to its transient buffer or move its candidate window.
    if (!self.hasMarkedText) {
        NSUInteger lines = _continuationLines;
        [self cancelContinuation];
        _markedGap = lines;
    }
    [super setMarkedText:value selectedRange:selection replacementRange:replacement];
    if (!self.hasMarkedText) _markedGap = 0;
}
- (void)unmarkText {
    _markedGap = 0;
    [super unmarkText];
}

// Keep the existing line endings in the document. Convert only inserted
// text, never the surrounding text, marked text or an undo replacement.
- (void)insertText:(id)value replacementRange:(NSRange)replacement {
    if (_markedGap && self.hasMarkedText && self.editable && self.sourceLineBreak.length &&
        self.markedRange.location==_continuationEnd && NSMaxRange(self.markedRange)==self.string.length &&
        (replacement.location==NSNotFound || NSEqualRanges(replacement,self.markedRange))) {
        NSString *s = [value isKindOfClass:NSAttributedString.class] ? [value string] : value;
        if ([s isKindOfClass:NSString.class] && s.length) {
            NSString *gap = [@"" stringByPaddingToLength:_markedGap*self.sourceLineBreak.length
                                              withString:self.sourceLineBreak startingAtIndex:0];
            value = [gap stringByAppendingString:s];
        }
    }
    _markedGap = 0;
    if (self.editable && self.sourceLineBreak && !self.hasMarkedText) {
        NSString *s = [value isKindOfClass:NSAttributedString.class] ? [value string] : value;
        if ([s isKindOfClass:NSString.class] && ([s containsString:@"\n"] || [s containsString:@"\r"])) {
            s = [s stringByReplacingOccurrencesOfString:@"\r\n" withString:@"\n"];
            s = [s stringByReplacingOccurrencesOfString:@"\r" withString:@"\n"];
            value = s = [s stringByReplacingOccurrencesOfString:@"\n" withString:self.sourceLineBreak];
        }
        if (_continuationLines && [s isKindOfClass:NSString.class] && s.length &&
            _continuationEnd == self.string.length && NSEqualRanges(self.selectedRange,NSMakeRange(_continuationEnd,0)) &&
            (replacement.location == NSNotFound || NSEqualRanges(replacement,self.selectedRange))) {
            NSString *gap = [@"" stringByPaddingToLength:_continuationLines*self.sourceLineBreak.length
                                              withString:self.sourceLineBreak startingAtIndex:0];
            [self cancelContinuation];
            [self breakUndoCoalescing];
            [super insertText:[gap stringByAppendingString:s] replacementRange:replacement];
            [self breakUndoCoalescing];
            return;
        }
    }
    [self cancelContinuation];
    [super insertText:value replacementRange:replacement];
}
// Rust gives us existing source with local edits, including any mixed line
// endings in a multiline selection. Bypass the paste/typing normalization.
- (BOOL)applyReplacement:(NSString *)string range:(NSRange)range selection:(NSRange)selection {
    if (!self.editable || self.hasMarkedText || self.selectedRanges.count != 1 ||
        !string || NSMaxRange(range) > self.string.length ||
        NSMaxRange(selection) > self.string.length - range.length + string.length) return NO;
    [self cancelContinuation];
    if (range.length || string.length) {
        [self breakUndoCoalescing];
        NSUInteger length = self.string.length - range.length + string.length;
        [super insertText:string replacementRange:range];
        [self breakUndoCoalescing];
        if (self.string.length != length) return NO;
    }
    self.selectedRange = selection;
    [self scrollRangeToVisible:selection];
    return YES;
}
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    NSEventModifierFlags keys = event.modifierFlags & (NSEventModifierFlagCommand | NSEventModifierFlagShift |
        NSEventModifierFlagControl | NSEventModifierFlagOption);
    if (keys == NSEventModifierFlagCommand && [event.charactersIgnoringModifiers isEqual:@"\r"] &&
        self.window.firstResponder == self && [_instantLayout toggleSelectedTask]) return YES;
    return [super performKeyEquivalent:event];
}
- (void)insertNewline:(id)sender {
    if (!_continuationLines && self.editable && !self.hasMarkedText && [self runFormat:JMDFmtEnter]) return;
    if (self.editable && self.sourceLineBreak && !self.hasMarkedText)
        [self insertText:self.sourceLineBreak replacementRange:NSMakeRange(NSNotFound,0)];
    else [super insertNewline:sender];
}
- (void)insertTab:(id)sender {
    if ([self runTable:JMDNextCell argument:nil]) return;
    if (self.editable && !self.hasMarkedText && [self runFormat:JMDFmtIndent]) return;
    [super insertTab:sender];
}
- (void)insertBacktab:(id)sender {
    if ([self runTable:JMDPreviousCell argument:nil]) return;
    if (self.editable && !self.hasMarkedText && [self runFormat:JMDFmtOutdent]) return;
    [super insertBacktab:sender];
}
- (BOOL)validateUserInterfaceItem:(id<NSValidatedUserInterfaceItem>)item {
    if (item.action == @selector(paste:) && self.editable && self.onImage && !self.hasMarkedText &&
        [NSPasteboard.generalPasteboard availableTypeFromArray:@[NSPasteboardTypePNG,NSPasteboardTypeTIFF]]) return YES;
    return [super validateUserInterfaceItem:item];
}
- (void)paste:(id)sender {
    if (self.editable && self.sourceLineBreak) {
        NSPasteboard *board = NSPasteboard.generalPasteboard;
        if (!self.hasMarkedText && self.onImage) {
            NSArray<NSURL *> *urls = [board readObjectsForClasses:@[NSURL.class]
                options:@{NSPasteboardURLReadingFileURLsOnlyKey:@YES}];
            if (urls.count == 1 && [[UTType typeWithFilenameExtension:urls.firstObject.pathExtension] conformsToType:UTTypeImage]) {
                self.onImage(urls.firstObject,nil);
                return;
            }
        }
        NSString *s = [board stringForType:NSPasteboardTypeString];
        if (s) {
            if (!_continuationLines && [self pasteCellsIfSelected:s]) return;
            [self breakUndoCoalescing];
            [self insertText:s replacementRange:NSMakeRange(NSNotFound,0)];
            [self breakUndoCoalescing];
        } else if (!self.hasMarkedText && self.onImage) {
            NSPasteboardType type = [board availableTypeFromArray:@[NSPasteboardTypePNG,NSPasteboardTypeTIFF]];
            NSData *bitmap = type ? [board dataForType:type] : nil;
            if (bitmap.length) self.onImage(nil,bitmap.copy);
            else NSBeep();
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
    [self clearTableHover];
    [self setHoveredRow:NSZeroRect];
    [super mouseExited:event];
}

- (void)mouseMoved:(NSEvent *)event {
    [super mouseMoved:event];
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    if (self.instantLayout) [self trackTableAt:p];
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
    if (_continuationLines && self.window.firstResponder == self && NSIntersectsRect(rect,_continuationCaret)) {
        [self.insertionPointColor setFill];
        NSRectFill(_continuationCaret);
    }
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
    if (self.instantLayout) [self drawTableHover];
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
    if (self.instantLayout && [types containsObject:NSPasteboardTypeString]) {
        NSString *cells = [self copyCells];
        if (cells) return [board setString:cells forType:NSPasteboardTypeString];
    }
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
    [self cancelContinuation];
    if (![self finishCell:YES]) return;
    if ([self handleTableHover:event]) return;
    NSPoint point = [self convertPoint:event.locationInWindow fromView:nil];
    if (event.clickCount == 1 && [_instantLayout toggleTaskAtPoint:point]) return;
    BOOL cell = self.instantLayout && !self.hasMarkedText &&
        !(event.modifierFlags & (NSEventModifierFlagShift | NSEventModifierFlagCommand | NSEventModifierFlagOption));
    if (cell && event.clickCount == 2 && [self selectCellAt:[self characterAtPoint:point] editing:YES]) return;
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
    if (event.clickCount == 1 &&
        !(event.modifierFlags & (NSEventModifierFlagShift | NSEventModifierFlagCommand | NSEventModifierFlagOption |
                                 NSEventModifierFlagControl)) && [self placeContinuationAtPoint:point]) return;
    // Let TextKit handle drags, including partial text within a single cell.
    if (cell && event.clickCount == 1 && !self.selectedRange.length)
        [self selectCellAt:self.selectedRange.location editing:NO];
}
- (void)copyItem:(NSMenuItem *)sender {
    [NSPasteboard.generalPasteboard clearContents];
    [NSPasteboard.generalPasteboard setString:sender.representedObject forType:NSPasteboardTypeString];
}
- (void)editHere:(NSMenuItem *)item {
    if (self.markup && _onInstant) _onInstant([item.representedObject rangeValue]);
}
- (NSMenu *)menuForEvent:(NSEvent *)event {
    if (self.editable && !self.hasMarkedText &&
        [self.delegate respondsToSelector:@selector(formatMarkdown:)]) {
        NSMenu *menu = [[super menuForEvent:event] copy] ?: [NSMenu new];
        if (self.selectedRange.length) {
            NSMenuItem *item = [menu insertItemWithTitle:@"格式" action:nil keyEquivalent:@"" atIndex:0];
            item.submenu = [[NSMenu alloc] initWithTitle:@"格式"];
            JMDAddFormatItems(item.submenu,self.delegate);
        }
        NSPoint point = [self convertPoint:event.locationInWindow fromView:nil];
        NSMenu *table = [self cellMenuAt:[self characterAtPoint:point]];
        if (table) [menu insertItemWithTitle:@"表格" action:nil keyEquivalent:@"" atIndex:0].submenu = table;
        return menu;
    }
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
    return [self initWithDefaults:defaults palette:[defaults integerForKey:@"palette"]];
}
- (instancetype)initForPrintWithDefaults:(NSUserDefaults *)defaults {
    return [self initWithDefaults:defaults palette:1];
}
- (instancetype)initWithDefaults:(NSUserDefaults *)defaults palette:(NSInteger)palette {
    if ((self = [super init])) {
        _theme = palette;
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
    if (flags & JMD_PREVIEW_HIGHLIGHT)
        attributes[NSBackgroundColorAttributeName] = [_background blendedColorWithFraction:_dark ? .28 : .38
            ofColor:[NSColor colorWithSRGBRed:1 green:.79 blue:.25 alpha:1]] ?: _chrome;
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
