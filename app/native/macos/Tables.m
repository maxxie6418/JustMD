#import "Tables.h"
#import "Style.h"

NSAttributedStringKey const JMDTableTag = @"JMDTableTag";
NSAttributedStringKey const JMDTableIcon = @"JMDTableIcon";
NSAttributedStringKey const JMDInlineTable = @"JMDInlineTable";

NSString *JMDColumnIcon(NSUInteger kind) {
    return @[@"Aa",@"◉",@"☰",@"◷",@"↗"][MIN(kind,4)];
}

// The prototype hashes UTF-16 units so identical options keep their colours.
NSUInteger JMDTagIndex(NSString *text) {
    uint32_t hash = 0;
    for (NSUInteger i=0;i<text.length;++i) hash = 31*hash+[text characterAtIndex:i];
    return llabs((int32_t)hash)%5;
}

NSColor *JMDTagColor(NSUInteger index, BOOL dark, BOOL background) {
    static const unsigned light[][2] = {{0xebf1f6,0x3b5870},{0xeaf3ed,0x376148},{0xf6efe3,0x785932},
                                        {0xf1edf6,0x5d4b73},{0xf6eaec,0x7e444d}};
    static const unsigned night[][2] = {{0x26333e,0xa2bed4},{0x24352c,0x93c4ab},{0x362f23,0xd1b78d},
                                        {0x2f2a39,0xbeb0d6},{0x38272b,0xd69fa8}};
    unsigned n = (dark ? night : light)[index%5][background ? 0 : 1];
    return [NSColor colorWithSRGBRed:(n>>16)/255.0 green:((n>>8)&255)/255.0 blue:(n&255)/255.0 alpha:1];
}

static CGFloat measure(NSString *text, NSFont *font) {
    return ceil([text sizeWithAttributes:@{NSFontAttributeName:font}].width);
}

// Leave the original comma and spaces in the storage for search, source
// alignment and copying. Their advance reserves both badges' inner padding.
static void tags(NSMutableAttributedString *body, NSRange value, BOOL multi, NSFont *font, BOOL dark) {
    if (value.length > 1024) return;
    NSString *text = [body.string substringWithRange:value];
    NSArray *parts = multi ? [text componentsSeparatedByString:@","] : @[text];
    if (parts.count > 64) return;
    NSUInteger offset = value.location;
    for (NSString *part in parts) {
        NSString *name = [part stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
        if (name.length) {
            NSUInteger key = JMDTagIndex(name);
            NSRange range = NSMakeRange(offset+[part rangeOfString:name].location,name.length);
            [body addAttributes:@{JMDTableTag:JMDTagColor(key,dark,YES),
                NSForegroundColorAttributeName:JMDTagColor(key,dark,NO),NSFontAttributeName:font} range:range];
        }
        offset += part.length;
        if (offset < NSMaxRange(value)) {
            CGFloat gap = 20 - measure(@",",font);
            if (offset+1 < NSMaxRange(value) && [body.string characterAtIndex:offset+1] == ' ')
                gap -= measure(@" ",font);
            [body addAttributes:@{NSForegroundColorAttributeName:NSColor.clearColor, NSKernAttributeName:@(gap)}
                          range:NSMakeRange(offset++,1)];
        }
    }
}

@implementation JMDTable {
    NSMutableArray<NSValue *> *_ranges;
    NSMutableArray<NSNumber *> *_alignments, *_kinds, *_widths;
    CGFloat _typeSize, _lastWidth;
    NSArray<NSNumber *> *_natural, *_unbroken;
    BOOL _grid;
}

- (instancetype)initWithColumns:(NSUInteger)columns {
    if ((self = [super init])) {
        _columns = columns;
        _ranges = [NSMutableArray array];
        _alignments = [NSMutableArray array];
        _kinds = [NSMutableArray array];
        _widths = [NSMutableArray array];
    }
    return self;
}

- (NSArray<NSValue *> *)cells { return _ranges; }
- (NSArray *)alignments { return _alignments; }
- (NSArray *)kinds { return _kinds; }
- (NSArray *)widths { return _widths; }

- (void)addCell:(NSRange)range alignment:(NSUInteger)alignment kind:(NSUInteger)kind width:(NSUInteger)width {
    if (_ranges.count < _columns) {
        [_alignments addObject:@(alignment)];
        [_kinds addObject:@(kind)];
        [_widths addObject:@(width)];
        _enhanced |= kind != 0 || width != 0;
    }
    [_ranges addObject:[NSValue valueWithRange:range]];
}

// Estimate the natural width from a bounded sample. A long note must not
// starve the other columns, and an explicit editor width takes precedence.
- (NSArray *)naturalWidths:(NSAttributedString *)body {
    NSMutableArray *sizes = [NSMutableArray array];
    NSMutableArray *minimums = [NSMutableArray array];
    for (NSUInteger c=0;c<_columns;++c) {
        NSInteger kind = _kinds[c].integerValue;
        CGFloat preferred = _widths[c].doubleValue;
        CGFloat minimum = _typeSize*2;
        if (!preferred || (kind >= 1 && kind <= 3)) {
            for (NSUInteger i=c; i<MIN(_ranges.count,_columns*64); i+=_columns) {
                NSRange range = _ranges[i].rangeValue;
                if (range.length < 2) continue;
                if (range.length > 128) { preferred = 310; break; }
                range.length--;
                NSString *text = [body.string substringWithRange:range];
                NSFont *font = [body attribute:NSFontAttributeName atIndex:range.location effectiveRange:NULL];
                CGFloat width = 0;
                if (i >= _columns && (kind == 1 || kind == 2)) {
                    for (NSString *part in [text componentsSeparatedByString:@","]) {
                        NSString *tag = [part stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet];
                        CGFloat token = measure(tag,font)+16;
                        minimum = MAX(minimum,MIN(128,token));
                        width += token+(width > 0 ? 4 : 0);
                    }
                } else {
                    for (NSString *line in [text componentsSeparatedByString:@"\u2028"])
                        width = MAX(width,measure(line,font));
                    if (_enhanced && i < _columns) width += c == 0 ? 20 : 14;
                    else if (kind == 4) width += 26;
                    else if (kind == 3) minimum = MAX(minimum,MIN(108,width));
                }
                preferred = MAX(preferred,MIN(kind == 4 ? 220 : 310,width+(_enhanced ? 24 : 16)));
            }
        }
        [sizes addObject:@(_widths[c].integerValue ?: MAX(44,preferred))];
        [minimums addObject:@(minimum)];
    }
    _unbroken = minimums;
    return sizes;
}

- (void)applyTo:(NSMutableAttributedString *)body style:(JMDStyle *)style width:(CGFloat)width {
    if (!_columns || !_ranges.count || _ranges.count % _columns ||
        NSMaxRange(_ranges.lastObject.rangeValue) > body.length) return;
    _typeSize = MAX(11,round(style.fontSize * (_enhanced ? .75 : .875)));
    _grid = _columns <= 16 && _columns*(_typeSize+8) <= 308 && _ranges.count <= 20000;
    NSFont *header = [NSFont systemFontOfSize:_typeSize weight:_enhanced ? NSFontWeightMedium : NSFontWeightSemibold];
    NSFont *option = [NSFont systemFontOfSize:_typeSize weight:NSFontWeightRegular];
    NSFont *date = [NSFont monospacedSystemFontOfSize:_typeSize weight:NSFontWeightRegular];
    NSMutableDictionary<NSFont *, NSFont *> *fonts = [NSMutableDictionary dictionary];
    [body beginEditing];
    for (NSUInteger i=0; i<_ranges.count; ++i) {
        NSRange cell = _ranges[i].rangeValue;
        NSUInteger row = i/_columns, column = i%_columns;
        NSUInteger end = NSMaxRange(cell)-1;
        unichar separator = _grid || column+1 == _columns ? '\n' : '\t';
        if ([body.string characterAtIndex:end] != separator)
            [body replaceCharactersInRange:NSMakeRange(end,1) withString:separator == '\n' ? @"\n" : @"\t"];
        if (!row) {
            [body addAttributes:@{NSFontAttributeName:header,NSToolTipAttributeName:@"双击表头展开表格，可查找、排序和拷贝所选行"} range:cell];
            continue;
        }
        // Keep emphasis, families and inline code while matching the table scale.
        [body enumerateAttribute:NSFontAttributeName inRange:cell options:0
            usingBlock:^(NSFont *font, NSRange range, BOOL *stop) {
                if (!font) return;
                if (!fonts[font]) {
                    CGFloat size = MAX(10,round(font.pointSize*self->_typeSize/style.fontSize));
                    fonts[font] = [NSFont fontWithDescriptor:font.fontDescriptor size:size] ?: font;
                }
                [body addAttribute:NSFontAttributeName value:fonts[font] range:range];
            }];
        if (cell.length <= 1) continue;
        NSInteger kind = _kinds[column].integerValue;
        NSRange value = NSMakeRange(cell.location,cell.length-1);
        if (kind == 1 || kind == 2) tags(body,value,kind == 2,option,style.dark);
        if (kind == 3) [body addAttribute:NSFontAttributeName value:date range:value];
    }
    if (_grid) {
        [body addAttribute:JMDInlineTable value:self range:NSUnionRange(_ranges.firstObject.rangeValue,
                                                                     _ranges.lastObject.rangeValue)];
        _natural = [self naturalWidths:body];
        _lastWidth = 0;
        [self resizeIn:body width:width storage:nil];
    }
    [body endEditing];
}

// Proportional widths normally let TextKit reflow without any extra work.
// Rebuild the paragraph blocks only when gutters must change for a tight page.
- (void)resizeIn:(NSMutableAttributedString *)body width:(CGFloat)width storage:(NSTextStorage *)storage {
    if (!_grid || width <= 0 || !_natural.count) return;
    CGFloat budget = MAX(308, floor(width/32)*32);
    if (_lastWidth == budget) return;
    _lastWidth = budget;
    CGFloat gutter = MIN(_enhanced ? 12 : 8,MAX(3,floor((budget/_columns-42)*.13)));
    CGFloat total = 0;
    for (NSNumber *size in _natural) total += size.doubleValue;

    // Constrain only small columns; the remaining width follows measured text.
    CGFloat fractions[16] = {0};
    CGFloat freeShare = 1;
    CGFloat floors[16], icons[16], insets[16];
    CGFloat headPadding = 0, bodyPadding = 0;
    CGFloat base = MIN(budget/_columns,_typeSize+2*gutter+2);
    CGFloat spare = budget-base*_columns, requested = 0;
    for (NSUInteger c=0;c<_columns;++c) {
        CGFloat comma = _kinds[c].integerValue == 2 ? 16 : 0;
        floors[c] = MAX(0,_unbroken[c].doubleValue+2*gutter+2+comma-base);
        requested += floors[c];
    }
    CGFloat multiplier = requested > 0 ? MIN(1,MAX(0,spare)/requested) : 0;
    for (NSUInteger c=0;c<_columns;++c) floors[c] = (base+floors[c]*multiplier)/budget;
    for (NSUInteger pass=0;pass<_columns && total>0;++pass) {
        BOOL changed = NO;
        for (NSUInteger c=0;c<_columns;++c) {
            if (fractions[c] || freeShare*_natural[c].doubleValue >= total*floors[c]) continue;
            fractions[c] = floors[c];
            freeShare -= floors[c];
            total -= _natural[c].doubleValue;
            changed = YES;
        }
        if (!changed) break;
    }
    // NSTextTable adds each row's padding before it normalizes columns.
    // Subtract it separately for header icons, tags and link buttons.
    NSMutableArray *dividers = [NSMutableArray arrayWithCapacity:_columns-1];
    CGFloat offset = 0;
    for (NSUInteger c=0;c<_columns;++c) {
        if (!fractions[c]) fractions[c] = total > 0 ? freeShare*_natural[c].doubleValue/total : floors[c];
        offset += fractions[c];
        if (c+1 < _columns) [dividers addObject:@(offset)];
        NSUInteger kind = _kinds[c].integerValue;
        CGFloat icon = kind ? 14 : 20, available = budget*fractions[c];
        icons[c] = _enhanced && available >= icon+2*gutter+_typeSize*2 ? icon : 0;
        insets[c] = MIN(gutter+((kind == 1 || kind == 2) ? 8 : 0),floor((available-_typeSize-2)/2));
        headPadding += 2*gutter+icons[c];
        bodyPadding += 2*insets[c] + (kind == 4 && available >= 26+2*insets[c]+_typeSize+1 ? 26 : 0);
    }

    _dividers = [dividers copy];
    NSTextTable *table = [NSTextTable new];
    table.numberOfColumns = _columns;
    table.layoutAlgorithm = NSTextTableLayoutAlgorithmFixed;
    table.collapsesBorders = YES;
    [table setContentWidth:100 type:NSTextBlockValueTypePercentage];
    [body beginEditing];
    [storage beginEditing];
    for (NSUInteger i=0;i<_ranges.count;++i) {
        NSRange cell = _ranges[i].rangeValue;
        NSUInteger row = i/_columns, col = i%_columns, kind = _kinds[col].unsignedIntegerValue;
        CGFloat available = budget*fractions[col];
        CGFloat inset = row ? insets[col] : gutter;
        BOOL url = row && kind == 4;
        CGFloat extra = !row ? icons[col] : url ? 26 : 0;
        if (available-2*inset-extra < _typeSize+1) extra = 0;
        NSTextTableBlock *block = [[NSTextTableBlock alloc] initWithTable:table
            startingRow:row rowSpan:1 startingColumn:col columnSpan:1];
        CGFloat padding = row ? bodyPadding : headPadding;
        CGFloat content = (fractions[col]*(budget+padding)-2*inset-extra)/budget;
        [block setContentWidth:100*content type:NSTextBlockValueTypePercentage];
        [block setWidth:8 type:NSTextBlockValueTypeAbsolute forLayer:NSTextBlockLayerPadding];
        [block setWidth:inset+extra type:NSTextBlockValueTypeAbsolute forLayer:NSTextBlockLayerPadding edge:NSMinXEdge];
        [block setWidth:inset type:NSTextBlockValueTypeAbsolute forLayer:NSTextBlockLayerPadding edge:NSMaxXEdge];
        if (!_enhanced || i+_columns < _ranges.count) {
            [block setWidth:1 type:NSTextBlockValueTypeAbsolute forLayer:NSTextBlockLayerBorder edge:NSMaxYEdge];
            [block setBorderColor:NSColor.clearColor];
        }
        if (!_enhanced && !row)
            [block setWidth:1 type:NSTextBlockValueTypeAbsolute forLayer:NSTextBlockLayerBorder edge:NSMinYEdge];
        block.verticalAlignment = NSTextBlockVerticalAlignmentMiddle;
        NSMutableParagraphStyle *p = [NSMutableParagraphStyle new];
        p.textBlocks = @[block];
        p.minimumLineHeight = MAX(row || !_enhanced ? 20 : 16,round(_typeSize*1.3));
        p.alignment = NSTextAlignmentLeft;
        if (row || !_enhanced) {
            if (_alignments[col].integerValue == 1) p.alignment = NSTextAlignmentCenter;
            if (_alignments[col].integerValue == 2) p.alignment = NSTextAlignmentRight;
        }
        if (url || (!row && _enhanced)) p.lineBreakMode = NSLineBreakByTruncatingTail;
        for (NSUInteger pass=0;pass<(storage ? 2 : 1);++pass) {
            NSMutableAttributedString *target = pass ? storage : body;
            [target addAttribute:NSParagraphStyleAttributeName value:p range:cell];
            NSRange first = NSMakeRange(cell.location,1);
            if (extra > 0) [target addAttribute:JMDTableIcon value:url ? @"link" : JMDColumnIcon(kind) range:first];
            else [target removeAttribute:JMDTableIcon range:first];
        }
    }
    [storage endEditing];
    [body endEditing];
}

- (void)restoreTabs:(NSMutableString *)selection inRange:(NSRange)range {
    if (_columns < 2 || selection.length != range.length ||
        range.location >= NSMaxRange(_ranges.lastObject.rangeValue)) return;
    for (NSUInteger i = 0; i < _ranges.count; ++i) {
        NSUInteger end = NSMaxRange(_ranges[i].rangeValue) - 1;
        if (end >= NSMaxRange(range)) break;
        if (end >= range.location && (i + 1) % _columns) {
            [selection replaceCharactersInRange:NSMakeRange(end - range.location, 1) withString:@"\t"];
        }
    }
}
@end
