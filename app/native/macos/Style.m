#import "Style.h"
#import "Core.h"
#import "Markup.h"

static NSAttributedStringKey const JMDQuoteInk = @"JMDQuoteInk";

@implementation JMDTextView
- (void)drawRect:(NSRect)rect {
    [self drawCodeInRect:rect];
    if (!self.string.length) { [super drawRect:rect]; return; }
    NSPoint origin = self.textContainerOrigin;
    NSLayoutManager *layout = self.layoutManager;
    NSRange glyphs = [layout glyphRangeForBoundingRect:NSOffsetRect(rect,-origin.x,-origin.y)
                                       inTextContainer:self.textContainer];
    NSRange visible = [layout characterRangeForGlyphRange:glyphs actualGlyphRange:NULL];
    if (self.markup.tables.count) {
        [self.textStorage enumerateAttribute:JMDTableTag inRange:visible options:0
            usingBlock:^(NSColor *tag, NSRange range, BOOL *stop) {
                if (!tag) return;
                [tag setFill];
                NSRange run = [layout glyphRangeForCharacterRange:range actualCharacterRange:NULL];
                NSFont *font = [self.textStorage attribute:NSFontAttributeName atIndex:range.location effectiveRange:NULL];
                [layout enumerateEnclosingRectsForGlyphRange:run withinSelectedGlyphRange:NSMakeRange(NSNotFound,0)
                    inTextContainer:self.textContainer usingBlock:^(NSRect box, BOOL *end) {
                        // The line box includes leading above short tags. Center
                        // their background on the type, even beside tall math.
                        NSUInteger glyph = [layout glyphIndexForPoint:NSMakePoint(NSMidX(box),NSMidY(box))
                            inTextContainer:self.textContainer];
                        if (glyph >= layout.numberOfGlyphs) return;
                        CGFloat baseline = NSMinY([layout lineFragmentRectForGlyphAtIndex:glyph effectiveRange:NULL])
                            + [layout locationForGlyphAtIndex:glyph].y;
                        box.size.height = MIN(box.size.height,ceil(font.pointSize*1.5));
                        box.origin.y = round(baseline-font.pointSize*.36-box.size.height/2);
                        box = NSOffsetRect(NSInsetRect(box,-3,0),origin.x,origin.y);
                        [[NSBezierPath bezierPathWithRoundedRect:box xRadius:4 yRadius:4] fill];
                    }];
            }];
    }
    [super drawRect:rect];
    // Decorate only visible quote lines without inserting extra characters.
    [self.textStorage enumerateAttribute:JMDQuoteInk inRange:visible options:0
        usingBlock:^(NSColor *ink, NSRange range, BOOL *stop) {
            if (!ink) return;
            NSRange lines = [layout glyphRangeForCharacterRange:range actualCharacterRange:NULL];
            NSRect bounds = [layout boundingRectForGlyphRange:lines inTextContainer:self.textContainer];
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
- (void)expandTable:(JMDTable *)table {
    [[self.markup viewerForTable:table text:self.string] showInWindow:self.window];
}
- (void)expandFromMenu:(NSMenuItem *)item { [self expandTable:item.representedObject]; }
- (void)mouseDown:(NSEvent *)event {
    NSPoint point = [self convertPoint:event.locationInWindow fromView:nil];
    if (self.markup && self.string.length) {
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
