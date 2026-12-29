#import "Properties.h"

typedef NS_ENUM(NSInteger, JMDCommand) {
    JMDTree, JMDFiles, JMDView, JMDPreferences, JMDAbout, JMDFocus,
    JMDRead, JMDInstant, JMDSource, JMDMore, JMDFind, JMDFocusOptions,
};

void JMDAddModeItems(NSMenu *menu, id target);
void JMDAddExportItems(NSMenu *menu, id target);

@interface JMDWindow : NSWindow
@property(nonatomic, copy) BOOL (^onEscape)(void);
@property(nonatomic, copy) void (^onFiles)(NSArray<NSURL *> *files);
@property(nonatomic, copy) void (^onDragFeedback)(BOOL visible);
@end

@interface JMDDropOverlay : NSView
@property(nonatomic) NSColor *ink;
@end

@interface JMDHeader : NSView
@property(nonatomic, readonly) NSView *exitPill;
@property(nonatomic, readonly) NSTextField *filename;
@property(nonatomic) BOOL home;
@property(nonatomic) BOOL instant;
@property(nonatomic, copy) void (^onSelectTab)(NSUInteger index);
@property(nonatomic, copy) void (^onCloseTab)(NSUInteger index);
- (void)setDirtyTabs:(NSIndexSet *)indexes saving:(BOOL)saving dirty:(BOOL)dirty;
- (void)setSaveLabel:(NSString *)label hint:(NSString *)hint;
- (void)setTabs:(NSArray<NSURL *> *)urls current:(NSUInteger)index;
- (void)setUntitledTabs:(NSIndexSet *)indexes;
@property(nonatomic, copy) void (^onCommand)(NSButton *);
- (NSButton *)button:(JMDCommand)command;
- (void)updateStyle:(JMDStyle *)style source:(BOOL)source focused:(BOOL)focus tree:(BOOL)tree;
@end

@interface JMDWidthGrip : NSView
@property(nonatomic, copy) void (^onDrag)(CGFloat x, BOOL reset, BOOL finished);
@end

// Tracks the top edge only in focus mode.
@interface JMDCanvas : NSView
@property(nonatomic, copy) void (^onHover)(BOOL);
@property(nonatomic, copy) void (^onAppearanceChange)(void);
@property(nonatomic) BOOL focused;
@end
