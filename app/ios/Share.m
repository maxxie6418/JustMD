#import "ReaderController.h"

// Read inside the extension's own sandbox. Never open the containing app.
@interface JMDShareController : JMDReaderController
@end

@implementation JMDShareController
- (BOOL)sharing { return YES; }
- (void)viewDidLoad {
    [super viewDidLoad];
    NSExtensionItem *item = self.extensionContext.inputItems.firstObject;
    [self receiveProvider:item.attachments.count == 1 ? item.attachments.firstObject : nil];
}
@end
