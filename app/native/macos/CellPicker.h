#import <Cocoa/Cocoa.h>

// The sheet owns its draft until the user explicitly confirms. The callback
// receives the whole value, including any newly created options.
void JMDChooseCell(NSWindow *window, NSUInteger kind, NSString *text, NSString *options,
                   void (^commit)(NSString *value));
