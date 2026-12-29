#import "Markup.h"
#import "CodeStyle.h"
#import <ImageIO/ImageIO.h>

@implementation JMDCodeBlock
@end

@interface JMDReference : NSObject
@property(nonatomic) NSRange range;
@property(nonatomic, copy) NSString *target, *title;
@end
@implementation JMDReference
@end

@interface JMDPicture : JMDReference
@property(nonatomic, copy) NSString *alt;
@property(nonatomic) BOOL requested, standalone;
@property(nonatomic, strong) NSImage *image;
@property(nonatomic) CGFloat width;
@end
@implementation JMDPicture
@end

static NSRange rangeOf(JMDSpan span) { return NSMakeRange(span.start,span.length); }
static NSString *stringOf(JMDBytes text) {
    return [[NSString alloc] initWithBytes:text.data length:text.length encoding:NSUTF8StringEncoding];
}
static void receiveBytes(void *context, const uint8_t *bytes, size_t length) {
    [(__bridge NSMutableData *)context appendBytes:bytes length:length];
}

@interface JMDMarkup ()
@property(nonatomic) BOOL interactive;
@property(nonatomic) NSMutableArray<JMDTable *> *grids;
@property(nonatomic) NSMutableArray<JMDCodeBlock *> *code;
@property(nonatomic) NSMutableArray<JMDReference *> *links;
@property(nonatomic) NSMutableArray<JMDPicture *> *pictures;
@property(nonatomic) NSMutableArray<JMDFigure *> *drawings;
@end

static void cell(void *context, size_t columns, size_t index, JMDSpan span, uint8_t alignment, uint8_t kind, uint16_t width) {
    JMDMarkup *markup = (__bridge JMDMarkup *)context;
    if (!index) [markup.grids addObject:[[JMDTable alloc] initWithColumns:columns]];
    [markup.grids.lastObject addCell:rangeOf(span) alignment:alignment
        kind:markup.interactive ? kind : 0 width:markup.interactive ? width : 0];
}
static void figure(void *context, JMDSpan span, uint8_t kind, JMDBytes source, float w, float h,
                   float baseline, const JMDDraw *items, size_t count) {
    JMDFigure *fig = [[JMDFigure alloc] initWithSize:NSMakeSize(w,h) baseline:baseline items:items count:count];
    fig.range = rangeOf(span);
    fig.kind = kind;
    fig.source = stringOf(source);
    [((__bridge JMDMarkup *)context).drawings addObject:fig];
}
static void block(void *context, JMDSpan span, JMDBytes language, JMDBytes content) {
    JMDCodeBlock *code = [JMDCodeBlock new];
    code.range = rangeOf(span);
    code.language = stringOf(language);
    code.source = stringOf(content);
    [((__bridge JMDMarkup *)context).code addObject:code];
}
static void hyperlink(void *context, JMDSpan span, JMDBytes target, JMDBytes title) {
    JMDReference *item = [JMDReference new];
    item.range = rangeOf(span);
    item.target = stringOf(target);
    item.title = stringOf(title);
    [((__bridge JMDMarkup *)context).links addObject:item];
}
static void picture(void *context, JMDSpan span, JMDBytes target, JMDBytes title, JMDBytes alt) {
    JMDPicture *item = [JMDPicture new];
    item.range = rangeOf(span);
    item.target = stringOf(target);
    item.title = stringOf(title);
    item.alt = stringOf(alt);
    [((__bridge JMDMarkup *)context).pictures addObject:item];
}

// Only decode an inert first-frame thumbnail from bounded, local bytes.
// Never give ImageIO a URL from Markdown or decode a full-size bitmap first.
static CGImageRef thumbnail(NSData *root, NSString *target) CF_RETURNS_RETAINED {
    NSData *path = [target dataUsingEncoding:NSUTF8StringEncoding];
    NSMutableData *data = [NSMutableData data];
    if (!jmd_image_data((JMDBytes){root.bytes, root.length}, (JMDBytes){path.bytes,path.length},
                        (__bridge void *)data, receiveBytes)) return NULL;
    CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)data,NULL);
    if (!source) return NULL;
    CGImageRef result = NULL;
    NSString *type = (__bridge NSString *)CGImageSourceGetType(source);
    if (type && [@[@"public.png",@"public.jpeg",@"com.compuserve.gif",@"public.webp",
                   @"org.webmproject.webp",@"com.microsoft.bmp",@"public.avif"] containsObject:type]
            && CGImageSourceGetCount(source)) {
        NSDictionary *info = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source,0,NULL));
        double w = [info[(__bridge NSString *)kCGImagePropertyPixelWidth] doubleValue];
        double h = [info[(__bridge NSString *)kCGImagePropertyPixelHeight] doubleValue];
        if (w > 0 && h > 0 && w*h <= 100000000) {
            NSDictionary *options = @{
                (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways:@YES,
                (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize:@1440,
                (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform:@YES,
                (__bridge NSString *)kCGImageSourceShouldCacheImmediately:@YES
            };
            result = CGImageSourceCreateThumbnailAtIndex(source,0,(__bridge CFDictionaryRef)options);
        }
    }
    CFRelease(source);
    return result;
}

@implementation JMDMarkup {
    NSMutableData *_root;
    NSOperationQueue *_decoders;
    NSUInteger _bytes;
    NSPopover *_viewer;
}
- (instancetype)initWithLoad:(const JMDLoad *)load interactiveTables:(BOOL)interactive {
    if ((self = [super init])) {
        _interactive = interactive;
        _grids = [NSMutableArray array];
        _code = [NSMutableArray array];
        _links = [NSMutableArray array];
        _pictures = [NSMutableArray array];
        _drawings = [NSMutableArray array];
        _root = [NSMutableData data];
        const JMDCallbacks callbacks = {cell, block, hyperlink, picture, figure};
        // The root callback receives the same opaque pointer as the elements.
        jmd_elements(load,(__bridge void *)self,&callbacks,receiveRoot);
    }
    return self;
}
static void receiveRoot(void *ctx, const uint8_t *bytes, size_t length) {
    [((__bridge JMDMarkup *)ctx)->_root appendBytes:bytes length:length];
}
- (void)dealloc { [_decoders cancelAllOperations]; }
- (NSArray *)tables { return _grids; }
- (NSArray *)blocks { return _code; }
- (NSArray *)figures { return _drawings; }

- (void)styleBody:(NSMutableAttributedString *)body style:(JMDStyle *)style width:(CGFloat)width {
    _style = style;
    [body beginEditing];
    for (JMDTable *grid in _grids) [grid applyTo:body style:style width:width];
    for (JMDFigure *fig in _drawings) [fig applyTo:body style:style width:width];
    for (JMDCodeBlock *b in _code) {
        if (!b.range.length) continue;
        NSMutableParagraphStyle *p = [NSMutableParagraphStyle new];
        p.headIndent = p.firstLineHeadIndent = 14;
        p.tailIndent = -14;
        p.minimumLineHeight = MAX(20,style.fontSize*1.45);
        [body addAttribute:NSParagraphStyleAttributeName value:p.copy range:b.range];
        NSRange first = [body.string lineRangeForRange:NSMakeRange(b.range.location,0)];
        p.paragraphSpacingBefore = 38;
        [body addAttribute:NSParagraphStyleAttributeName value:p.copy range:NSIntersectionRange(first,b.range)];
        NSRange last = [body.string lineRangeForRange:NSMakeRange(NSMaxRange(b.range)-1,0)];
        if (last.location != first.location) p.paragraphSpacingBefore = 0;
        p.paragraphSpacing = 20;
        [body addAttribute:NSParagraphStyleAttributeName value:p.copy range:NSIntersectionRange(last,b.range)];
        JMDHighlightCode(body,b.range,b.language,style);
    }
    NSUInteger index = 0;
    for (JMDReference *ref in _links) {
        NSString *hint = ref.title.length ? [NSString stringWithFormat:@"%@\n%@",ref.title,ref.target] : ref.target;
        // A view click is resolved by the current Rust session. Never attach an
        // arbitrary scheme to a system control that might open it by default.
        BOOL tableURL = ref.range.length && [[body attribute:JMDTableIcon atIndex:ref.range.location
            effectiveRange:NULL] isEqual:@"link"];
        [body addAttributes:@{NSLinkAttributeName:@(index++),NSToolTipAttributeName:hint,
            NSForegroundColorAttributeName:tableURL ? style.secondary : style.accent,
            NSUnderlineStyleAttributeName:@(tableURL ? NSUnderlineStyleNone : NSUnderlineStyleSingle)} range:ref.range];
    }
    for (JMDPicture *pic in _pictures) {
        NSUInteger offset = pic.range.location;
        NSParagraphStyle *p = [body attribute:NSParagraphStyleAttributeName atIndex:offset effectiveRange:NULL];
        NSUInteger end = NSMaxRange(pic.range);
        pic.standalone = !p.textBlocks.count && (!offset || [body.string characterAtIndex:offset-1] == '\n')
            && (end == body.length || [body.string characterAtIndex:end] == '\n');
        pic.width = 0;
        [self applyPicture:pic to:body width:width];
    }
    [body endEditing];
}

- (void)applyPicture:(JMDPicture *)pic to:(NSMutableAttributedString *)body width:(CGFloat)width {
    NSRange marker = NSMakeRange(pic.range.location,1);
    [body replaceCharactersInRange:marker withString:pic.image ? @"\uFFFC" : @"▧"];
    NSString *hint = pic.title.length ? pic.title : pic.target;
    if (!pic.image && pic.requested) hint = [@"未能显示本地图片 · " stringByAppendingString:hint];
    [body addAttribute:NSToolTipAttributeName value:hint range:pic.range];
    if (!pic.image) {
        [body addAttribute:NSForegroundColorAttributeName value:_style.secondary range:marker];
        return;
    }
    NSSize original = pic.image.size;
    CGFloat limit = pic.standalone ? MAX(80,width-4) : _style.fontSize;
    CGFloat scale = MIN(1,MIN(limit/original.width,(pic.standalone ? 520 : _style.fontSize)/original.height));
    NSImage *display = pic.image.copy;
    display.size = NSMakeSize(MAX(1,floor(original.width*scale)),MAX(1,floor(original.height*scale)));
    NSTextAttachment *attachment = [NSTextAttachment new];
    attachment.attachmentCell = [[NSTextAttachmentCell alloc] initImageCell:display];
    [body addAttribute:NSAttachmentAttributeName value:attachment range:marker];
    if (pic.standalone) {
        NSMutableParagraphStyle *p = [NSMutableParagraphStyle new];
        p.alignment = NSTextAlignmentCenter;
        p.paragraphSpacing = _style.paragraph;
        [body addAttributes:@{NSParagraphStyleAttributeName:p, NSForegroundColorAttributeName:_style.secondary,
            NSFontAttributeName:[NSFont systemFontOfSize:12]} range:pic.range];
    }
    pic.width = width;
}
- (void)resizeImages:(NSMutableAttributedString *)body width:(CGFloat)width view:(NSTextStorage *)storage {
    for (JMDTable *grid in _grids) [grid resizeIn:body width:width storage:storage];
    for (JMDFigure *fig in _drawings) {
        [fig applyTo:body style:_style width:width];
        [storage setAttributes:[body attributesAtIndex:fig.range.location effectiveRange:NULL] range:fig.range];
    }
    for (JMDPicture *pic in _pictures) {
        if (pic.image && pic.width != width) {
            [self applyPicture:pic to:body width:width];
            NSRange marker = NSMakeRange(pic.range.location,1);
            [storage setAttributes:[body attributesAtIndex:marker.location effectiveRange:NULL] range:marker];
        }
    }
}

// Called only for a private export snapshot on its serial worker, before
// handing the snapshot to the main thread for print layout. Missing images
// keep their alternative text, just as in the reader.
- (void)loadPrintImages {
    for (JMDPicture *pic in _pictures) {
        if (_bytes >= 48*1024*1024) break;
        CGImageRef thumb = thumbnail(_root,pic.target);
        if (!thumb) continue;
        NSUInteger cost = CGImageGetBytesPerRow(thumb)*CGImageGetHeight(thumb);
        if (_bytes+cost <= 48*1024*1024) {
            pic.image = [[NSImage alloc] initWithCGImage:thumb size:NSZeroSize];
            _bytes += cost;
        }
        CGImageRelease(thumb);
    }
}

- (void)loadImagesNear:(NSUInteger)location {
    if (!_pictures.count || _bytes >= 48*1024*1024) return;
    if (!_decoders) {
        _decoders = [NSOperationQueue new];
        _decoders.maxConcurrentOperationCount = 1;
        _decoders.qualityOfService = NSQualityOfServiceUtility;
    }
    NSData *root = _root;
    __weak JMDMarkup *owner = self;
    for (JMDPicture *pic in _pictures) {
        if (pic.range.location > location + 4500 || _decoders.operationCount >= 6) break;
        if (pic.requested || NSMaxRange(pic.range)+400 < location) continue;
        pic.requested = YES;
        [_decoders addOperationWithBlock:^{
            @autoreleasepool {
                CGImageRef thumb = thumbnail(root,pic.target);
                dispatch_async(dispatch_get_main_queue(), ^{
                    JMDMarkup *markup = owner;
                    if (thumb) {
                        NSUInteger bytes = CGImageGetBytesPerRow(thumb)*CGImageGetHeight(thumb);
                        if (markup && markup->_bytes+bytes <= 48*1024*1024) {
                            pic.image = [[NSImage alloc] initWithCGImage:thumb size:NSZeroSize];
                            markup->_bytes += bytes;
                        }
                        CGImageRelease(thumb);
                    }
                    if (markup.imageReady) markup.imageReady(pic.range);
                });
            }
        }];
    }
}

- (void)refreshPicture:(NSRange)range body:(NSMutableAttributedString *)body width:(CGFloat)width {
    for (JMDPicture *pic in _pictures) {
        if (pic.range.location == range.location) {
            [self applyPicture:pic to:body width:width];
            break;
        }
    }
}
- (NSString *)plainText:(NSString *)text range:(NSRange)range {
    NSMutableString *copy = [[text substringWithRange:range] mutableCopy];
    if ([copy containsString:@"\n"])
        for (JMDTable *table in _grids) [table restoreTabs:copy inRange:range];
    if (![copy containsString:@"\uFFFC"] && ![copy containsString:@"▧"]) return copy;
    // Replace markers from the end, since one formula can expand to many units.
    NSUInteger i = _drawings.count, j = _pictures.count;
    while (i || j) {
        JMDFigure *fig = i ? _drawings[i-1] : nil;
        JMDPicture *pic = j ? _pictures[j-1] : nil;
        BOOL drawing = !pic || (fig && fig.range.location > pic.range.location);
        NSUInteger offset = drawing ? _drawings[--i].range.location : _pictures[--j].range.location;
        if (offset < range.location) break;
        if (offset < NSMaxRange(range)) {
            NSString *value = drawing ? fig.source : @"";
            if (drawing && fig.kind == JMDMermaid)
                value = [value stringByTrimmingCharactersInSet:NSCharacterSet.newlineCharacterSet];
            [copy replaceCharactersInRange:NSMakeRange(offset-range.location,1) withString:value];
        }
    }
    return copy;
}
- (JMDTableViewer *)viewerForTable:(JMDTable *)table text:(NSString *)text {
    if (![_grids containsObject:table] || NSMaxRange(table.cells.lastObject.rangeValue) > text.length)
        return nil;
    NSMutableArray *values = [NSMutableArray arrayWithCapacity:table.cells.count];
    for (NSValue *cell in table.cells) {
        NSRange range = cell.rangeValue;
        range.length--;
        [values addObject:[self plainText:text range:range]];
    }
    return [[JMDTableViewer alloc] initWithTable:table values:values style:_style];
}
- (JMDFigure *)figureAt:(NSUInteger)position {
    for (JMDFigure *fig in _drawings) {
        if (fig.range.location > position) break;
        if (fig.range.location == position) return fig;
    }
    return nil;
}
- (JMDCodeBlock *)blockAt:(NSUInteger)position {
    for (JMDCodeBlock *b in _code) if (NSLocationInRange(position,b.range)) return b;
    return nil;
}
- (NSString *)linkAt:(NSUInteger)position {
    for (JMDReference *ref in _links) if (NSLocationInRange(position,ref.range)) return ref.target;
    return nil;
}
- (BOOL)showImageAt:(NSUInteger)position inView:(NSTextView *)view anchor:(NSRect)rect {
    // Anchor to the clicked cell, even if the pointer has since moved.
    NSRect anchor = NSIntersectionRect(rect,view.visibleRect);
    if (NSIsEmptyRect(anchor)) return NO;
    JMDFigure *fig = [self figureAt:position];
    NSSize screen = view.window.screen.visibleFrame.size;
    if (fig) {
        [self showPreview:[fig previewWithStyle:_style limit:NSMakeSize(screen.width*.75,screen.height*.7)]
                   inView:view anchor:anchor];
        return YES;
    }
    for (JMDPicture *pic in _pictures) {
        if (!pic.image || position != pic.range.location) continue;
        NSSize size = pic.image.size;
        CGFloat scale = MIN(1,MIN(screen.width*.75/size.width,screen.height*.7/size.height));
        NSImageView *preview = [NSImageView imageViewWithImage:pic.image];
        preview.imageScaling = NSImageScaleProportionallyUpOrDown;
        preview.frame = NSMakeRect(0,0,size.width*scale,size.height*scale);
        [self showPreview:preview inView:view anchor:anchor];
        return YES;
    }
    return NO;
}
- (void)showPreview:(NSView *)preview inView:(NSTextView *)view anchor:(NSRect)anchor {
    [_viewer close];
    _viewer = [NSPopover new];
    _viewer.behavior = NSPopoverBehaviorTransient;
    _viewer.animates = NO;
    _viewer.contentViewController = [NSViewController new];
    _viewer.contentViewController.view = preview;
    [_viewer showRelativeToRect:NSMakeRect(NSMidX(anchor),NSMidY(anchor),1,1) ofView:view preferredEdge:NSRectEdgeMaxY];
}
@end

@implementation JMDTextView (Blocks)
- (NSRect)copyRectFor:(JMDCodeBlock *)block {
    if (block.range.location >= self.string.length) return NSZeroRect;
    NSUInteger glyph = [self.layoutManager glyphIndexForCharacterAtIndex:block.range.location];
    NSRect line = [self.layoutManager lineFragmentUsedRectForGlyphAtIndex:glyph effectiveRange:NULL];
    NSPoint origin = self.textContainerOrigin;
    return NSMakeRect(origin.x+self.textContainer.containerSize.width-67, origin.y+NSMinY(line)-29,56,21);
}

- (void)drawCodeInRect:(NSRect)rect {
    JMDMarkup *markup = self.markup;
    if (!markup.blocks.count || !self.string.length) return;
    NSPoint origin = self.textContainerOrigin;
    NSLayoutManager *layout = self.layoutManager;
    NSRect region = NSOffsetRect(NSInsetRect(rect,0,-50),-origin.x,-origin.y);
    NSRange glyphs = [layout glyphRangeForBoundingRect:region inTextContainer:self.textContainer];
    NSRange visible = [layout characterRangeForGlyphRange:glyphs actualGlyphRange:NULL];
    for (JMDCodeBlock *b in markup.blocks) {
        if (b.range.location >= NSMaxRange(visible)) break;
        NSRange part = NSIntersectionRange(visible,b.range);
        if (!part.length) continue;
        NSRange lines = [layout glyphRangeForCharacterRange:part actualCharacterRange:NULL];
        NSRect body = [layout boundingRectForGlyphRange:lines inTextContainer:self.textContainer];
        BOOL first = part.location == b.range.location;
        CGFloat y = first ? NSMinY([self copyRectFor:b])-5 : origin.y+NSMinY(body)-4;
        CGFloat bottom = origin.y+NSMaxY(body)+8;
        NSRect box = NSMakeRect(origin.x,y,self.textContainer.containerSize.width,MAX(1,bottom-y));
        NSBezierPath *path = [NSBezierPath bezierPathWithRoundedRect:box xRadius:8 yRadius:8];
        [markup.style.chrome setFill];
        [path fill];
        [markup.style.separator setStroke];
        [path stroke];
        if (!first) continue;
        NSRect copy = [self copyRectFor:b];
        NSDictionary *label = @{NSFontAttributeName:[NSFont monospacedSystemFontOfSize:11 weight:NSFontWeightMedium],
                                NSForegroundColorAttributeName:markup.style.secondary};
        NSString *lang = b.language.length ? b.language : @"text";
        [lang drawInRect:NSMakeRect(origin.x+14,copy.origin.y+3,MAX(1,NSWidth(box)-90),16)
          withAttributes:label];
        if (!NSGraphicsContext.currentContext.isDrawingToScreen) continue;
        [markup.style.separator setFill];
        [[NSBezierPath bezierPathWithRoundedRect:copy xRadius:5 yRadius:5] fill];
        NSString *title = b.copiedUntil > NSProcessInfo.processInfo.systemUptime ? @"已复制" : @"复制";
        NSDictionary *attr = @{NSFontAttributeName:[NSFont systemFontOfSize:11 weight:NSFontWeightMedium],
                               NSForegroundColorAttributeName:markup.style.accent};
        NSSize size = [title sizeWithAttributes:attr];
        [title drawAtPoint:NSMakePoint(NSMidX(copy)-size.width/2,NSMidY(copy)-size.height/2) withAttributes:attr];
    }
}

- (BOOL)copyCodeAt:(NSUInteger)position to:(NSPasteboard *)board {
    JMDCodeBlock *block = [self.markup blockAt:position];
    if (!block) return NO;
    [board clearContents];
    if (![board setString:block.source forType:NSPasteboardTypeString]) return NO;
    block.copiedUntil = NSProcessInfo.processInfo.systemUptime + 1.25;
    [self setNeedsDisplayInRect:[self copyRectFor:block]];
    __weak JMDTextView *weak = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 1300*NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
        weak.needsDisplay = YES;
    });
    return YES;
}
@end
