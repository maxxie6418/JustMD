#import "Reader.h"

static NSMenu *section(NSMenu *bar, NSString *title) {
    NSMenuItem *item = [bar addItemWithTitle:title action:nil keyEquivalent:@""];
    item.submenu = [[NSMenu alloc] initWithTitle:title];
    return item.submenu;
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        __attribute__((objc_precise_lifetime)) JMDReader *reader = [JMDReader new];
        NSApp.delegate = reader;
        NSMenu *bar = [NSMenu new];
        NSMenu *app = section(bar, @"JustMD Native");
        [app addItemWithTitle:@"退出原生预览" action:@selector(terminate:) keyEquivalent:@"q"];
        NSMenu *file = section(bar, @"文件");
        [file addItemWithTitle:@"打开…" action:@selector(choose:) keyEquivalent:@"o"].target = reader;
        [file addItemWithTitle:@"关闭窗口" action:@selector(performClose:) keyEquivalent:@"w"];
        NSMenu *edit = section(bar, @"编辑");
        [edit addItemWithTitle:@"拷贝" action:@selector(copy:) keyEquivalent:@"c"];
        [edit addItemWithTitle:@"拷贝 Markdown 源码" action:@selector(copySource:) keyEquivalent:@"C"].target = reader;
        [edit addItemWithTitle:@"全选" action:@selector(selectAll:) keyEquivalent:@"a"];
        [edit addItem:NSMenuItem.separatorItem];
        [edit addItemWithTitle:@"查找…" action:@selector(performTextFinderAction:) keyEquivalent:@"f"].tag = NSTextFinderActionShowFindInterface;
        [edit addItemWithTitle:@"查找下一个" action:@selector(performTextFinderAction:) keyEquivalent:@"g"].tag = NSTextFinderActionNextMatch;
        [edit addItemWithTitle:@"查找上一个" action:@selector(performTextFinderAction:) keyEquivalent:@"G"].tag = NSTextFinderActionPreviousMatch;
        NSApp.mainMenu = bar;
        [NSApp run];
    }
}
