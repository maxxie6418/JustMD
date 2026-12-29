#import "ReaderController.h"

@interface JMDApp : UIResponder <UIApplicationDelegate>
@property(nonatomic) UIWindow *window;
@end

@implementation JMDApp
- (BOOL)application:(UIApplication *)app didFinishLaunchingWithOptions:(NSDictionary *)options {
    self.window = [[UIWindow alloc] initWithFrame:UIScreen.mainScreen.bounds];
    self.window.rootViewController = [JMDReaderController new];
    [self.window makeKeyAndVisible];
    return YES;
}
- (BOOL)application:(UIApplication *)app openURL:(NSURL *)url options:(NSDictionary *)options {
    return [(JMDReaderController *)self.window.rootViewController openURL:url];
}
@end

int main(int argc, char **argv) {
    @autoreleasepool { return UIApplicationMain(argc,argv,nil,NSStringFromClass(JMDApp.class)); }
}
