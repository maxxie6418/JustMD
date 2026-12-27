#import "Style.h"
#import "Core.h"

static NSAttributedStringKey const JMDQuoteInk = @"JMDQuoteInk";

@implementation JMDTextView
- (void)drawRect:(NSRect)rect {
    [super drawRect:rect];
    if (!self.string.length) return;
    // Decorate only visible quote lines without inserting extra characters.
    NSPoint origin = self.textContainerOrigin;
    NSLayoutManager *layout = self.layoutManager;
    NSRange glyphs = [layout glyphRangeForBoundingRect:NSOffsetRect(rect,-origin.x,-origin.y)
                                       inTextContainer:self.textContainer];
    NSRange visible = [layout characterRangeForGlyphRange:glyphs actualGlyphRange:NULL];
    [self.textStorage enumerateAttribute:JMDQuoteInk inRange:visible options:0
        usingBlock:^(NSColor *ink, NSRange range, BOOL *stop) {
            if (!ink) return;
            NSRange lines = [layout glyphRangeForCharacterRange:range actualCharacterRange:NULL];
            NSRect bounds = [layout boundingRectForGlyphRange:lines inTextContainer:self.textContainer];
            [ink setFill];
            NSRectFill(NSMakeRect(origin.x,origin.y+NSMinY(bounds),3,NSHeight(bounds)));
        }];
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
    NSColor *color = flags & 128 ? _accent : flags & 64 ? _secondary : _foreground;
    NSMutableDictionary *attributes = [@{NSFontAttributeName:font, NSParagraphStyleAttributeName:p,
        NSForegroundColorAttributeName:color, NSObliquenessAttributeName:@(flags & 16 ? .2 : 0)} mutableCopy];
    if (code) attributes[NSBackgroundColorAttributeName] = _chrome;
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
