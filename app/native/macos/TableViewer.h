#import <Cocoa/Cocoa.h>

@class JMDTable, JMDStyle;
BOOL JMDOpenTableAddress(NSString *text);

// A temporary view of the table. Sorting and filtering only reorder row IDs.
@interface JMDTableViewer : NSObject
@property(nonatomic, readonly) NSTableView *grid;
@property(nonatomic, readonly) NSSearchField *search;
// Pass the original display offset to the reader's validated link action.
@property(nonatomic, copy) void (^openLinkAt)(NSUInteger position);
@property(nonatomic, copy) void (^jumpToCell)(NSUInteger row, NSUInteger column);
- (instancetype)initWithTable:(JMDTable *)table values:(NSArray<NSString *> *)values style:(JMDStyle *)style;
- (void)showInWindow:(NSWindow *)window;
- (void)close:(id)sender;
- (BOOL)copySelectionToPasteboard:(NSPasteboard *)board;
@end
