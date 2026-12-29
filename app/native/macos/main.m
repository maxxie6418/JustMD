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
        __attribute__((objc_precise_lifetime)) JMDApplication *reader = [JMDApplication new];
        NSApp.delegate = reader;
        NSMenu *bar = [NSMenu new];
        NSMenu *app = section(bar, @"JustMD Native");
        [app addItemWithTitle:@"主题风格…" action:@selector(toggleAppearance:) keyEquivalent:@","].target = reader;
        [app addItemWithTitle:@"退出 JustMD Native" action:@selector(terminate:) keyEquivalent:@"q"];
        NSMenu *file = section(bar, @"文件");
        [file addItemWithTitle:@"新建文档" action:@selector(newDocument:) keyEquivalent:@"n"].target = reader;
        [file addItemWithTitle:@"首页" action:@selector(showHome:) keyEquivalent:@"H"].target = reader;
        [file addItemWithTitle:@"打开…" action:@selector(choose:) keyEquivalent:@"o"].target = reader;
        [file addItemWithTitle:@"在新窗口打开…" action:@selector(openInNewWindow:) keyEquivalent:@"O"].target = reader;
        [file addItemWithTitle:@"打开文件夹…" action:@selector(chooseFolder:) keyEquivalent:@""].target = reader;
        [file addItemWithTitle:@"恢复未保存的文档…" action:@selector(recoverDocuments:) keyEquivalent:@""].target = reader;
        [file addItem:NSMenuItem.separatorItem];
        [file addItemWithTitle:@"保存" action:@selector(saveDocument:) keyEquivalent:@"s"].target = reader;
        [file addItemWithTitle:@"另存为副本…" action:@selector(saveDocumentAs:) keyEquivalent:@"S"].target = reader;
        JMDAddExportItems(file,reader);
        [file addItem:NSMenuItem.separatorItem];
        [file addItemWithTitle:@"关闭文档" action:@selector(closeCurrent:) keyEquivalent:@"w"].target = reader;
        [file addItemWithTitle:@"关闭窗口" action:@selector(performClose:) keyEquivalent:@"W"];
        NSMenu *edit = section(bar, @"编辑");
        [edit addItemWithTitle:@"撤销" action:@selector(undo:) keyEquivalent:@"z"];
        [edit addItemWithTitle:@"重做" action:@selector(redo:) keyEquivalent:@"Z"];
        [edit addItem:NSMenuItem.separatorItem];
        [edit addItemWithTitle:@"剪切" action:@selector(cut:) keyEquivalent:@"x"];
        [edit addItemWithTitle:@"拷贝" action:@selector(copy:) keyEquivalent:@"c"];
        [edit addItemWithTitle:@"粘贴" action:@selector(paste:) keyEquivalent:@"v"];
        [edit addItemWithTitle:@"拷贝 Markdown 源码" action:@selector(copySource:) keyEquivalent:@"C"].target = reader;
        NSMenuItem *copyCode = [edit addItemWithTitle:@"拷贝当前代码块" action:@selector(copyCode:) keyEquivalent:@"c"];
        copyCode.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagOption;
        copyCode.target = reader;
        [edit addItemWithTitle:@"全选" action:@selector(selectAll:) keyEquivalent:@"a"];
        [edit addItem:NSMenuItem.separatorItem];
        NSArray *findLabels = @[@"查找…",@"查找下一个",@"查找上一个"], *findKeys = @[@"f",@"g",@"G"];
        for (NSInteger i=0; i<findLabels.count; ++i) {
            NSMenuItem *item = [edit addItemWithTitle:findLabels[i] action:@selector(find:) keyEquivalent:findKeys[i]];
            item.target = reader;
            item.tag = i == 2 ? -1 : i;
        }
        JMDAddFormatItems(section(bar,@"格式"),reader);
        NSMenu *view = section(bar, @"视图");
        [view addItemWithTitle:@"切换刻度尺与常驻大纲" action:@selector(toggleOutline:) keyEquivalent:@"\\"].target = reader;
        JMDAddModeItems(view,reader);
        JMDAddToolbarItems(view,reader);
        [view addItemWithTitle:@"文档树" action:@selector(toggleTree:) keyEquivalent:@"b"].target = reader;
        [view addItemWithTitle:@"专注模式" action:@selector(toggleFocus:) keyEquivalent:@"F"].target = reader;
        [view addItem:NSMenuItem.separatorItem];
        NSArray *sizes = @[@"放大", @"缩小", @"恢复默认字号"], *keys = @[@"=", @"-", @"0"];
        for (NSInteger i = 0; i < sizes.count; ++i) {
            NSMenuItem *item = [view addItemWithTitle:sizes[i] action:@selector(adjustSize:) keyEquivalent:keys[i]];
            item.target = reader;
            item.tag = i == 0 ? 1 : i == 1 ? -1 : 0;
        }
        NSMenu *windows = section(bar, @"窗口");
        for (NSInteger direction = -1; direction <= 1; direction += 2) {
            NSMenuItem *tab = [windows addItemWithTitle:direction < 0 ? @"上一个标签" : @"下一个标签"
                action:@selector(cycleTabs:) keyEquivalent:@"\t"];
            tab.target = reader;
            tab.tag = direction;
            tab.keyEquivalentModifierMask = NSEventModifierFlagControl | (direction < 0 ? NSEventModifierFlagShift : 0);
        }
        [windows addItemWithTitle:@"最小化" action:@selector(performMiniaturize:) keyEquivalent:@"m"];
        [windows addItemWithTitle:@"缩放" action:@selector(performZoom:) keyEquivalent:@""];
        NSApp.windowsMenu = windows;
        NSApp.mainMenu = bar;
        [NSApp run];
    }
}
