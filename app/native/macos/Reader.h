#import <Cocoa/Cocoa.h>

@interface JMDReader : NSObject <NSApplicationDelegate, NSWindowDelegate>
@property(nonatomic, readonly) NSWindow *window;
@property(nonatomic, readonly) NSTextView *text;
@property(nonatomic, readonly) NSOperationQueue *loads;
- (void)openURL:(NSURL *)url;
- (void)showError:(NSString *)message;
- (NSString *)sourceText;
- (void)choose:(id)sender;
- (void)copySource:(id)sender;
@end
