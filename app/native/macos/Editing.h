#import "Style.h"

// Lazily allocated on first entry into source mode. AppKit owns typing
// coalescing and IME handling. The tab owns its own undo stack and baseline.
@interface JMDSourceSession : NSObject
@property(nonatomic, readonly) NSUndoManager *undo;
@property(nonatomic, copy) NSString *text;
@property(nonatomic, readonly) NSString *lineBreak, *baseline;
@property(nonatomic, readonly) BOOL dirty;
@property(nonatomic) BOOL needsPreview;
// A preview can map several source positions to one rendered character.
@property(nonatomic) BOOL hasSelectionPair;
@property(nonatomic) NSRange editorSelection, previewSelection;

- (instancetype)initWithOriginal:(NSString *)original;
- (void)changed:(NSString *)live;
- (void)saved:(NSString *)snapshot live:(NSString *)live;
@end

typedef void (^JMDWriteCompletion)(uint64_t revision, NSString *error);
// A zero revision with no error identifies a conflict, including deletion.
void JMDWriteSource(NSOperationQueue *worker, NSURL *url, NSString *snapshot,
                    BOOL bom, uint64_t expected, NSURL *copy, JMDWriteCompletion completion);
