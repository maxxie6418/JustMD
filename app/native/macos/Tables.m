#import "Tables.h"
#import "Style.h"

@implementation JMDTable {
    NSMutableArray<NSValue *> *_ranges;
    NSMutableArray<NSNumber *> *_alignments;
}

- (instancetype)initWithColumns:(NSUInteger)columns {
    if ((self = [super init])) {
        _columns = columns;
        _ranges = [NSMutableArray array];
        _alignments = [NSMutableArray array];
    }
    return self;
}

- (NSArray<NSValue *> *)cells { return _ranges; }

- (void)addCell:(NSRange)range alignment:(NSUInteger)alignment {
    if (_ranges.count < _columns) [_alignments addObject:@(alignment)];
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
            [body enumerateAttribute:NSFontAttributeName inRange:cell options:0
                usingBlock:^(NSFont *font, NSRange range, BOOL *stop) {
                    if (!font) return;
                    NSFontDescriptor *descriptor = font.fontDescriptor;
                    descriptor = [descriptor fontDescriptorWithSymbolicTraits:descriptor.symbolicTraits | NSFontBoldTrait];
                    NSFont *bold = [NSFont fontWithDescriptor:descriptor size:font.pointSize];
                    if (bold) [body addAttribute:NSFontAttributeName value:bold range:range];
                }];
        }
        if (!grid) continue; // Wide or very large tables remain selectable wrapped TSV.
        NSTextTableBlock *block = [[NSTextTableBlock alloc] initWithTable:table
            startingRow:row rowSpan:1 startingColumn:column columnSpan:1];
        [block setContentWidth:100.0 / _columns type:NSTextBlockValueTypePercentage];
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
