#import "Figures.h"

// Copy the borrowed UTF-8 labels while the worker still owns the document.
@interface JMDPart : NSObject {
@public
    JMDDraw op;
    NSString *text;
}
@end
@implementation JMDPart
@end

@interface JMDAttachmentCell : NSTextAttachmentCell
@property(nonatomic) CGFloat descent;
@end
@implementation JMDAttachmentCell
- (NSPoint)cellBaselineOffset { return NSMakePoint(0,-_descent); }
@end

static NSBezierPath *shapePath(uint8_t kind, NSRect r) {
    switch (kind) {
        case 1: return [NSBezierPath bezierPathWithRoundedRect:r xRadius:7 yRadius:7];
        case 2: return [NSBezierPath bezierPathWithRoundedRect:r xRadius:NSHeight(r)/2 yRadius:NSHeight(r)/2];
        case 3: return [NSBezierPath bezierPathWithOvalInRect:r];
        case 4: {
            NSBezierPath *path = [NSBezierPath bezierPath];
            [path moveToPoint:NSMakePoint(NSMidX(r),NSMinY(r))];
            [path lineToPoint:NSMakePoint(NSMaxX(r),NSMidY(r))];
            [path lineToPoint:NSMakePoint(NSMidX(r),NSMaxY(r))];
            [path lineToPoint:NSMakePoint(NSMinX(r),NSMidY(r))];
            [path closePath];
            return path;
        }
        default: return [NSBezierPath bezierPathWithRect:r];
    }
}

static void drawLabel(NSString *text, JMDDraw p, NSColor *color) {
    CGFloat size = p.weight;
    BOOL math = p.variant >= 2;
    NSFont *font = nil;
    if (math) font = [NSFont fontWithName:p.variant == 3 ? @"STIXTwoText-Italic" : @"STIXTwoMath" size:size];
    if (!font) font = [NSFont systemFontOfSize:size weight:p.variant == 1 ? NSFontWeightSemibold : NSFontWeightRegular];
    NSDictionary *attrs = @{NSFontAttributeName:font,NSForegroundColorAttributeName:color};
    NSSize label = [text sizeWithAttributes:attrs];
    if (!math && label.width > p.w && p.w > 0) {
        font = [NSFont fontWithDescriptor:font.fontDescriptor size:size*p.w/label.width];
        attrs = @{NSFontAttributeName:font,NSForegroundColorAttributeName:color};
        label = [text sizeWithAttributes:attrs];
    }
    CGFloat top = p.y+p.h/2-(math ? font.ascender-size*.25 : label.height/2);
    [text drawAtPoint:NSMakePoint(p.x+(p.w-label.width)/2,top) withAttributes:attrs];
}

@implementation JMDFigure {
    NSArray<JMDPart *> *_parts;
    NSSize _size;
    CGFloat _baseline;
}
- (instancetype)initWithSize:(NSSize)size baseline:(CGFloat)baseline items:(const JMDDraw *)items count:(size_t)count {
    if ((self = [super init])) {
        _size = size;
        _baseline = baseline;
        NSMutableArray *parts = [NSMutableArray arrayWithCapacity:count];
        for (size_t i=0;i<count;++i) {
            JMDPart *part = [JMDPart new];
            part->op = items[i];
            JMDBytes label = items[i].label;
            part->op.label = (JMDBytes){0};
            if (label.length) part->text = [[NSString alloc] initWithBytes:label.data length:label.length
                                                               encoding:NSUTF8StringEncoding];
            [parts addObject:part];
        }
        _parts = parts;
    }
    return self;
}

// AppKit draws the vector instructions on demand at the destination scale,
// including in a magnified preview. No intermediate web view or bitmap file.
- (NSImage *)imageWithStyle:(JMDStyle *)style scale:(CGFloat)scale opaque:(BOOL)opaque {
    NSSize size = NSMakeSize(ceil(_size.width*scale),ceil(_size.height*scale));
    NSArray<JMDPart *> *parts = _parts;
    NSColor *tint = [style.background blendedColorWithFraction:.12 ofColor:style.accent] ?: style.chrome;
    NSArray<NSColor *> *inks = @[style.foreground,style.secondary,style.accent,style.separator,
                                 style.background,style.chrome,tint,NSColor.clearColor];
    return [NSImage imageWithSize:size flipped:YES drawingHandler:^BOOL(NSRect rect) {
        [NSGraphicsContext saveGraphicsState];
        if (opaque) { [style.background setFill]; NSRectFill(rect); }
        NSAffineTransform *transform = [NSAffineTransform transform];
        [transform scaleBy:scale];
        [transform concat];
        for (JMDPart *part in parts) {
            JMDDraw p = part->op;
            if (p.op == 2) {
                drawLabel(part->text,p,inks[p.ink]);
                continue;
            }
            NSBezierPath *path;
            if (p.op == 0) {
                path = [NSBezierPath bezierPath];
                [path moveToPoint:NSMakePoint(p.x,p.y)];
                [path lineToPoint:NSMakePoint(p.w,p.h)];
                if (p.variant) [path setLineDash:(CGFloat[]){5,4} count:2 phase:0];
            } else {
                path = shapePath(p.variant,NSMakeRect(p.x,p.y,p.w,p.h));
                [inks[p.fill] setFill];
                [path fill];
            }
            if (p.weight > 0) {
                [inks[p.ink] setStroke];
                path.lineWidth = p.weight;
                path.lineJoinStyle = NSLineJoinStyleRound;
                [path stroke];
            }
        }
        [NSGraphicsContext restoreGraphicsState];
        return YES;
    }];
}
- (void)applyTo:(NSMutableAttributedString *)body style:(JMDStyle *)style width:(CGFloat)width {
    NSParagraphStyle *para = [body attribute:NSParagraphStyleAttributeName atIndex:_range.location effectiveRange:NULL];
    NSTextTableBlock *block = (NSTextTableBlock *)para.textBlocks.firstObject;
    if ([block isKindOfClass:NSTextTableBlock.class]) {
        width = MAX(16,width * block.contentWidth / 100.0 - 18);
    }
    BOOL alone = _kind != JMDInline && !block &&
        (!_range.location || [body.string characterAtIndex:_range.location-1]=='\n') &&
        (NSMaxRange(_range) == body.length || [body.string characterAtIndex:NSMaxRange(_range)]=='\n');
    CGFloat scale = MIN(style.fontSize/16.0, MIN(MAX(16,width-6)/_size.width,600/_size.height));
    NSImage *image = [self imageWithStyle:style scale:scale opaque:NO];
    JMDAttachmentCell *cell = [[JMDAttachmentCell alloc] initImageCell:image];
    cell.descent = alone ? 0 : image.size.height-_baseline*scale;
    NSTextAttachment *attachment = [NSTextAttachment new];
    attachment.attachmentCell = cell;
    NSString *hint = _kind == JMDMermaid ? @"单击放大 · 右键拷贝 Mermaid 源码" : _source;
    [body addAttributes:@{NSAttachmentAttributeName:attachment,NSToolTipAttributeName:hint} range:_range];
    if (alone) {
        NSMutableParagraphStyle *p = [para mutableCopy] ?: [NSMutableParagraphStyle new];
        p.alignment = NSTextAlignmentCenter;
        p.paragraphSpacingBefore = 8;
        p.paragraphSpacing = style.paragraph+8;
        [body addAttribute:NSParagraphStyleAttributeName value:p range:_range];
    }
}
- (NSView *)previewWithStyle:(JMDStyle *)style limit:(NSSize)limit {
    CGFloat scale = _kind == JMDMermaid ? 1.4 : 2.4;
    NSImage *image = [self imageWithStyle:style scale:scale opaque:YES];
    NSImageView *view = [NSImageView imageViewWithImage:image];
    view.frame = NSMakeRect(0,0,image.size.width+32,image.size.height+32);
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0,0,
        MIN(limit.width,NSWidth(view.frame)),MIN(limit.height,NSHeight(view.frame)))];
    scroll.backgroundColor = style.background;
    scroll.hasVerticalScroller = NSHeight(view.frame) > limit.height;
    scroll.hasHorizontalScroller = NSWidth(view.frame) > limit.width;
    scroll.documentView = view;
    [view scrollPoint:NSMakePoint(0,NSHeight(view.frame))];
    return scroll;
}
@end
