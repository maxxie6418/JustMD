#import <UIKit/UIKit.h>

@interface JMDReaderController : UIViewController
- (BOOL)sharing;
- (BOOL)openURL:(NSURL *)url;
- (void)receiveProvider:(NSItemProvider *)provider;
@end
