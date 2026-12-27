#import <Cocoa/Cocoa.h>

@class JMDTable, JMDStyle;

// A temporary view of the table. Sorting and filtering only reorder row IDs.
@interface JMDTableViewer : NSObject
@property(nonatomic, readonly) NSTableView *grid;
@property(nonatomic, readonly) NSSearchField *search;
- (instancetype)initWithTable:(JMDTable *)table values:(NSArray<NSString *> *)values style:(JMDStyle *)style;
- (void)showInWindow:(NSWindow *)window;
- (void)close:(id)sender;
- (BOOL)copySelectionToPasteboard:(NSPasteboard *)board;
@end
