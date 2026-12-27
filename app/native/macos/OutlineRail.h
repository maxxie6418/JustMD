#import <Cocoa/Cocoa.h>

// Floats over the document. Only the ruler or its expanded panel handles input.
@interface JMDOutlineRail : NSView
@property(nonatomic) NSInteger mode; // 0 ruler, 1 pinned outline, 2 hidden
@property(nonatomic) NSInteger currentIndex; // -1 before the first heading
@property(nonatomic, copy) void (^onJump)(NSInteger index);
@property(nonatomic, copy) void (^onModeChange)(NSInteger mode);
@property(nonatomic, readonly) NSInteger headingCount;
@property(nonatomic, readonly) BOOL expanded;
- (void)setTitles:(NSArray<NSString *> *)titles levels:(NSArray<NSNumber *> *)levels;
- (void)setForeground:(NSColor *)foreground secondary:(NSColor *)secondary
               accent:(NSColor *)accent background:(NSColor *)background;
- (NSRect)rectForHeadingAtIndex:(NSInteger)index;
- (void)activateHeadingAtIndex:(NSInteger)index;
@end
