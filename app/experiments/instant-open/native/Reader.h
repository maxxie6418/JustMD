#pragma once
#import <Cocoa/Cocoa.h>

static void mark(const char *stage) {
    if (getenv("JUSTMD_PROBE")) fprintf(stderr, "PROBE %s\n", stage);
}

static NSDictionary *attributes(uint32_t flags) {
    static NSDictionary *cache[256];
    if (cache[flags]) return cache[flags];
    unsigned heading = flags & 7;
    CGFloat sizes[] = {15,29,22,17,16,15,14};
    CGFloat size = sizes[heading];
    NSFontWeight weight = heading || (flags & 8) ? NSFontWeightSemibold : NSFontWeightRegular;
    NSFont *font = flags & 32 ? [NSFont monospacedSystemFontOfSize:14 weight:weight]
                              : [NSFont systemFontOfSize:size weight:weight];
    NSMutableParagraphStyle *p = [NSMutableParagraphStyle new];
    p.minimumLineHeight = size * (heading ? 1.35 : 1.75);
    p.paragraphSpacing = heading == 1 ? 18 : 10;
    p.paragraphSpacingBefore = heading > 1 ? 14 : 0;
    if (flags & 64) p.headIndent = p.firstLineHeadIndent = 18;
    NSColor *color = flags & 128 ? NSColor.linkColor :
                     flags & 64 ? NSColor.secondaryLabelColor : NSColor.labelColor;
    return cache[flags] = @{NSFontAttributeName:font, NSParagraphStyleAttributeName:p,
                            NSForegroundColorAttributeName:color, NSObliquenessAttributeName:@(flags & 16 ? .2 : 0)};
}

@interface Reader : NSObject <NSApplicationDelegate, NSWindowDelegate>
@property(strong) NSWindow *window;
@property(strong) NSTextView *text;
- (void)openURL:(NSURL *)url;
@end
