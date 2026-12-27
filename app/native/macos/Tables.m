#import "Tables.h"
#import "Style.h"

NSAttributedStringKey const JMDTableTag = @"JMDTableTag";

static NSColor *color(unsigned n) {
    return [NSColor colorWithSRGBRed:(n>>16)/255.0 green:((n>>8)&255)/255.0 blue:(n&255)/255.0 alpha:1];
}

// Match the editor's stable UTF-16 tag hash. Keep the separators in the
// underlying text so searching and copying a multi-select cell are lossless.
static void tags(NSMutableAttributedString *body, NSRange value, BOOL multi, JMDStyle *style) {
    static const unsigned light[][2] = {{0xe6edf0,0x35566a},{0xe8eadf,0x465a35},{0xf2e8d5,0x754b23},
                                        {0xeee8ef,0x624c69},{0xf5e5dd,0x803f32}};
    static const unsigned dark[][2] = {{0x2c4057,0xbad4f0},{0x364433,0xc0d8a9},{0x50412f,0xe7c699},
                                       {0x44374c,0xd5bce1},{0x51362e,0xefbdab}};
    if (value.length > 1024) return;
    NSString *text = [body.string substringWithRange:value];
    NSArray *names = multi ? [text componentsSeparatedByString:@","] : @[text];
    if (names.count > 64) return;
    NSUInteger offset = value.location;
    for (NSString *part in names) {
        NSString *name = [part stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
        if (name.length) {
            uint32_t hash = 0;
            for (NSUInteger i=0;i<name.length;++i) hash = 31*hash + [name characterAtIndex:i];
            NSUInteger key = llabs((int32_t)hash)%5;
            const unsigned *pair = style.dark ? dark[key] : light[key];
            NSRange range = NSMakeRange(offset+[part rangeOfString:name].location,name.length);
            [body addAttributes:@{JMDTableTag:color(pair[0]),NSForegroundColorAttributeName:color(pair[1]),
                NSFontAttributeName:[NSFont systemFontOfSize:MAX(11,round(style.fontSize*.86))]} range:range];
        }
        offset += part.length;
        if (offset < NSMaxRange(value))
            [body addAttribute:NSForegroundColorAttributeName value:NSColor.clearColor range:NSMakeRange(offset++,1)];
    }
}

@implementation JMDTable {
    NSMutableArray<NSValue *> *_ranges;
    NSMutableArray<NSNumber *> *_alignments, *_kinds, *_widths;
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
    }
    [_ranges addObject:[NSValue valueWithRange:range]];
}

- (void)applyTo:(NSMutableAttributedString *)body style:(JMDStyle *)style {
    if (!_columns || !_ranges.count || _ranges.count % _columns ||
        NSMaxRange(_ranges.lastObject.rangeValue) > body.length) return;

    // A native table must still fit after resizing to the minimum page
    // (400 pt window minus two 46 pt gutters). Keep at least one CJK glyph
    // and 4 pt of padding per side. Limit expensive native cell layout.
    CGFloat cellWidth = 308.0 / _columns;
    BOOL grid = cellWidth >= style.fontSize + 8 && _ranges.count <= 20000;
    CGFloat padding = MIN(7, floor((cellWidth - style.fontSize) / 2));
    // Respect relative editor widths while preserving at least one glyph
    // and the padding on each side in a minimum-width reader.
    CGFloat weight = 0, smallest = 560;
    for (NSNumber *value in _widths) {
        CGFloat width = value.integerValue ?: 160;
        weight += width;
        smallest = MIN(smallest,width);
    }
    CGFloat minimum = (style.fontSize+8)/308.0;
    CGFloat share = smallest/weight;
    CGFloat blend = share >= minimum ? 1 : MAX(0,(1.0/_columns-minimum)/(1.0/_columns-share));
    padding = MIN(padding,floor((308*(blend*share+(1-blend)/_columns)-style.fontSize)/2));
    NSTextTable *table = nil;
    if (grid) {
        table = [NSTextTable new];
        table.numberOfColumns = _columns;
        table.layoutAlgorithm = NSTextTableLayoutAlgorithmFixed;
        table.collapsesBorders = YES;
        [table setContentWidth:100 type:NSTextBlockValueTypePercentage];
    }
    [body beginEditing];
    for (NSUInteger i = 0; i < _ranges.count; i++) {
        NSRange cell = _ranges[i].rangeValue;
        NSUInteger row = i / _columns, column = i % _columns;
        // AppKit needs a separate paragraph for every cell. A one-for-one
        // substitution preserves selections and the source-to-display map.
        NSUInteger end = NSMaxRange(cell) - 1;
        unichar separator = grid || column + 1 == _columns ? '\n' : '\t';
        if ([body.string characterAtIndex:end] != separator)
            [body replaceCharactersInRange:NSMakeRange(end,1) withString:separator == '\n' ? @"\n" : @"\t"];

        if (!row) {
            [body addAttribute:NSToolTipAttributeName value:@"双击表头展开表格，可查找、排序和拷贝所选行" range:cell];
            [body enumerateAttribute:NSFontAttributeName inRange:cell options:0
                usingBlock:^(NSFont *font, NSRange range, BOOL *stop) {
                    if (!font) return;
                    NSFontDescriptor *descriptor = font.fontDescriptor;
                    descriptor = [descriptor fontDescriptorWithSymbolicTraits:descriptor.symbolicTraits | NSFontBoldTrait];
                    NSFont *bold = [NSFont fontWithDescriptor:descriptor size:font.pointSize];
                    if (bold) [body addAttribute:NSFontAttributeName value:bold range:range];
                }];
        }
        NSInteger kind = _kinds[column].integerValue;
        if (row && kind && cell.length > 1) {
            NSRange value = NSMakeRange(cell.location,cell.length-1);
            if (kind == 1 || kind == 2) tags(body,value,kind == 2,style);
            if (kind == 3) [body addAttribute:NSFontAttributeName
                value:[NSFont monospacedDigitSystemFontOfSize:style.fontSize*.94 weight:NSFontWeightRegular] range:value];
        }
        if (!grid) continue; // Wide or very large tables remain selectable wrapped TSV.
        NSTextTableBlock *block = [[NSTextTableBlock alloc] initWithTable:table
            startingRow:row rowSpan:1 startingColumn:column columnSpan:1];
        CGFloat fraction = (_widths[column].integerValue ?: 160) / weight;
        [block setContentWidth:100*(blend*fraction+(1-blend)/_columns) type:NSTextBlockValueTypePercentage];
        [block setWidth:padding type:NSTextBlockValueTypeAbsolute forLayer:NSTextBlockLayerPadding];
        [block setWidth:1 type:NSTextBlockValueTypeAbsolute forLayer:NSTextBlockLayerBorder edge:NSMaxYEdge];
        [block setBorderColor:style.separator];
        block.verticalAlignment = NSTextBlockVerticalAlignmentMiddle;
        if (!row) block.backgroundColor = style.chrome;
        NSMutableParagraphStyle *paragraph = [NSMutableParagraphStyle new];
        paragraph.textBlocks = @[block];
        paragraph.minimumLineHeight = style.fontSize * MIN(1.48,style.lineHeight / 100.0);
        switch (_alignments[column].integerValue) {
            case 1: paragraph.alignment = NSTextAlignmentCenter; break;
            case 2: paragraph.alignment = NSTextAlignmentRight; break;
            default: paragraph.alignment = NSTextAlignmentLeft;
        }
        [body addAttribute:NSParagraphStyleAttributeName value:paragraph range:cell];
    }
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
