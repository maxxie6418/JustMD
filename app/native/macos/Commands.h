#import "Style.h"

@class JMDReader;

// IDs 1–26 agree with src/macos/commands.rs. Higher IDs are AppKit actions.
typedef NS_ENUM(NSInteger, JMDFormat) {
    JMDFmtBold = 1, JMDFmtItalic, JMDFmtStrike, JMDFmtHighlight, JMDFmtCode,
    JMDFmtQuote, JMDFmtBullet, JMDFmtOrdered, JMDFmtTask, JMDFmtRule,
    JMDFmtFence, JMDFmtMermaid, JMDFmtTable, JMDFmtLink,
    JMDFmtEnter, JMDFmtIndent, JMDFmtOutdent,
    JMDFmtH1 = 21, JMDFmtH2, JMDFmtH3, JMDFmtH4, JMDFmtH5, JMDFmtH6,
    JMDFmtImage = 30, JMDFmtEmoji, JMDFmtTheme, JMDFmtSize,
};

typedef NS_ENUM(NSInteger, JMDToolbarMode) {
    JMDToolbarFloat, JMDToolbarTop, JMDToolbarHidden
};

NSString *JMDFormatName(JMDFormat command);
void JMDAddFormatItems(NSMenu *menu, id target);
void JMDAddToolbarItems(NSMenu *menu, id target);

@interface JMDFormatBar : NSView
@property(nonatomic, weak) JMDReader *reader;
- (NSButton *)button:(JMDFormat)command;
- (void)updateStyle:(JMDStyle *)style pinned:(BOOL)pinned;
- (void)refreshSelection;
@end

@interface JMDTextView (Commands)
- (BOOL)runFormat:(JMDFormat)command;
- (BOOL)insertImageURL:(NSURL *)url;
- (BOOL)editProperty:(NSString *)key value:(NSString *)value;
@end

typedef NS_ENUM(NSInteger, JMDTableAction) {
    JMDSetCell = 1, JMDPasteCells, JMDNextCell, JMDPreviousCell, JMDInsertRow, JMDDeleteRow,
    JMDInsertColumn, JMDDeleteColumn, JMDMoveRowUp, JMDMoveRowDown, JMDMoveColumnLeft, JMDMoveColumnRight,
    JMDAlignLeft, JMDAlignCenter, JMDAlignRight, JMDAlignAuto, JMDColumnWidth, JMDColumnText,
    JMDColumnSingle, JMDColumnMulti, JMDColumnDate, JMDColumnURL, JMDColumnOptions, JMDSortAscending,
    JMDSortDescending, JMDSetTypedCell, JMDMoveRowTo, JMDMoveColumnTo, JMDJumpToCell,
    JMDViewTable = 40, JMDOpenAddress, JMDClearCell,
};

@interface JMDTextView (Tables)
- (BOOL)runTable:(JMDTableAction)action argument:(NSString *)value;
- (BOOL)selectCellAt:(NSUInteger)at editing:(BOOL)edit;
- (NSString *)copyCells;
- (BOOL)pasteCellsIfSelected:(NSString *)text;
- (NSMenu *)cellMenuAt:(NSUInteger)at;
- (BOOL)finishCell:(BOOL)commit;
@end

@interface JMDTextView (TableHover)
- (void)trackTableAt:(NSPoint)point;
- (void)clearTableHover;
- (void)drawTableHover;
- (BOOL)handleTableHover:(NSEvent *)event;
@end
