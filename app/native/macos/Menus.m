#import "Reader.h"

static NSMenuItem *item(NSMenu *menu, NSString *label, id target, SEL action, NSString *key) {
    NSMenuItem *entry = [menu addItemWithTitle:label action:action keyEquivalent:key ?: @""];
    entry.target = target;
    return entry;
}

static NSMenu *submenu(NSMenu *parent, NSString *label) {
    NSMenu *menu = [[NSMenu alloc] initWithTitle:label];
    item(parent,label,nil,nil,nil).submenu = menu;
    return menu;
}

@implementation JMDReader (Menus)
- (void)performCommand:(NSButton *)sender {
    switch (sender.tag) {
        case JMDTree: [self toggleTree:sender]; break;
        case JMDFocus: [self toggleFocus:sender]; break;
        case JMDAbout: [NSApp orderFrontStandardAboutPanel:sender]; break;
        case JMDRead:
        case JMDSource:
            if (self.showingSource != (sender.tag == JMDSource)) [self toggleSource:sender];
            break;
        case JMDFind: [self find:sender]; break;
        default: {
            NSMenu *menu = [self menuForCommand:sender.tag];
            [menu popUpMenuPositioningItem:nil atLocation:NSMakePoint(0,sender.flipped ? NSHeight(sender.bounds)+4 : -4) inView:sender];
        }
    }
}
- (void)adjustSize:(NSMenuItem *)item {
    [self setPreference:@"fontSize" value:item.tag ? MIN(32, MAX(12, self.style.fontSize+item.tag)) : 16];
}
- (void)selectOption:(NSMenuItem *)item {
    [self setPreference:item.representedObject value:item.tag];
}
- (void)recentFile:(NSMenuItem *)item {
    [self openRelated:[NSURL fileURLWithPath:item.representedObject]];
}
- (void)clearRecent:(id)sender {
    [self.defaults removeObjectForKey:@"recent"];
    [NSNotificationCenter.defaultCenter postNotificationName:@"JMDRecentChanged" object:self.defaults];
}
- (void)toggle:(NSMenu *)menu title:(NSString *)title key:(NSString *)key inverted:(BOOL)inverted {
    NSMenuItem *entry = item(menu,title,self,@selector(selectOption:),nil);
    BOOL value = [self.defaults boolForKey:key];
    entry.state = value != inverted;
    entry.tag = !value;
    entry.representedObject = key;
}
- (void)options:(NSMenu *)menu key:(NSString *)key labels:(NSArray *)labels
         values:(NSArray<NSNumber *> *)values current:(NSInteger)current {
    for (NSUInteger i = 0; i < labels.count; i++) {
        NSMenuItem *entry = item(menu,labels[i],self,@selector(selectOption:),nil);
        entry.tag = values ? values[i].integerValue : i;
        entry.representedObject = key;
        entry.state = current == entry.tag;
        if ([key isEqual:@"palette"]) entry.image = [JMDStyle swatch:i];
    }
}
- (void)autosaveOptions:(NSMenu *)menu {
    [self options:submenu(menu,@"自动保存") key:@"autoSaveMode"
        labels:@[@"关闭",@"修改即存",@"每 3 分钟",@"每 5 分钟"] values:nil current:self.autosaveMode];
}
- (void)themeOptions:(NSMenu *)menu {
    [self options:submenu(menu,@"主题配色") key:@"palette" labels:JMDStyle.names values:nil current:self.style.theme];
    [self options:submenu(menu,@"文档字体") key:@"family" labels:@[@"跟随主题",@"系统字体",@"宋体",@"等宽"]
            values:nil current:self.style.family];
    NSMenu *sizes = submenu(menu,[NSString stringWithFormat:@"正文字号   %ld",self.style.fontSize]);
    item(sizes,@"放大",self,@selector(adjustSize:),@"=").tag = 1;
    item(sizes,@"缩小",self,@selector(adjustSize:),@"-").tag = -1;
    item(sizes,@"恢复默认",self,@selector(adjustSize:),@"0");
    [sizes addItem:NSMenuItem.separatorItem];
    NSArray *labels = @[@"12",@"14",@"16",@"18",@"20",@"22",@"24",@"28",@"32"];
    [self options:sizes key:@"fontSize" labels:labels values:[labels valueForKey:@"integerValue"] current:self.style.fontSize];
    [self options:submenu(menu,@"行高") key:@"lineHeight" labels:@[@"紧凑  1.4",@"标准  1.65",@"舒展  1.9",@"宽松  2.1"]
        values:@[@140,@165,@190,@210] current:self.style.lineHeight];
    [self options:submenu(menu,@"段落间距") key:@"paragraph" labels:@[@"无",@"小",@"标准",@"大"]
        values:@[@0,@5,@9,@16] current:self.style.paragraph];
}
- (NSMenu *)menuForCommand:(JMDCommand)command {
    NSMenu *menu = [NSMenu new];
    if (command == JMDFiles) {
        item(menu,@"新建文档",self,@selector(newDocument:),@"n");
        if (!self.home) item(menu,@"首页",self,@selector(showHome:),@"H");
        else if (self.tabURLs.count) item(menu,@"返回文档",self,@selector(resumeDocument:),nil);
        item(menu,@"打开文件…",NSApp.delegate,@selector(choose:),@"o");
        item(menu,@"在新窗口打开…",NSApp.delegate,@selector(openInNewWindow:),@"O");
        NSMenu *recent = submenu(menu,@"打开最近");
        for (NSString *path in [self.defaults stringArrayForKey:@"recent"]) {
            NSMenuItem *entry = item(recent,path.lastPathComponent,self,@selector(recentFile:),nil);
            entry.representedObject = path;
            entry.toolTip = path;
        }
        if (recent.numberOfItems) {
            [recent addItem:NSMenuItem.separatorItem];
            item(recent,@"清除最近记录",self,@selector(clearRecent:),nil);
        } else item(recent,@"暂无最近文档",nil,nil,nil);
        item(menu,@"打开文件夹…",self,@selector(chooseFolder:),nil);
        NSUInteger count = self.recoveryCount;
        NSString *recover = count ? [NSString stringWithFormat:@"恢复未保存的文档（%lu）",count] : @"恢复未保存的文档…";
        item(menu,recover,self,@selector(recoverDocuments:),nil);
        [menu addItem:NSMenuItem.separatorItem];
        if (!self.home) {
            item(menu,@"保存",self,@selector(saveDocument:),@"s");
            item(menu,self.window.representedURL ? @"另存为副本…" : @"保存到…",self,@selector(saveDocumentAs:),@"S");
            item(menu,@"拷贝 Markdown 源码",self,@selector(copySource:),@"C");
            [menu addItem:NSMenuItem.separatorItem];
        }
        BOOL tab = !self.home && self.multiple;
        if (tab) item(menu,@"关闭当前标签",NSApp.delegate,@selector(closeCurrent:),@"w");
        item(menu,@"关闭窗口",self.window,@selector(performClose:),tab ? @"W" : @"w");
    } else if (command == JMDFocusOptions) {
        [self options:submenu(menu,@"文档属性") key:@"propertiesAtTop" labels:@[@"状态胶囊",@"文档顶部"]
                values:nil current:[self.defaults boolForKey:@"propertiesAtTop"]];
        [self toggle:menu title:@"字数胶囊" key:@"focusStatus" inverted:NO];
        [self toggle:menu title:@"大纲视图" key:@"focusOutline" inverted:NO];
    } else if (command == JMDPreferences) {
        [self options:submenu(menu,@"文档打开方式") key:@"multiTab" labels:@[@"单文档",@"多标签"]
                values:nil current:self.multiple];
        [self autosaveOptions:menu];
        [self toggle:menu title:@"首页显示最近文档" key:@"hideRecent" inverted:YES];
        [menu addItem:NSMenuItem.separatorItem];
        item(menu,@"主题风格…",self,@selector(toggleAppearance:),@",").state = self.appearanceOpen;
        [self themeOptions:menu];
    } else {
        item(menu,@"主题风格…",self,@selector(toggleAppearance:),@",").state = self.appearanceOpen;
        if (command == JMDMore) {
            [self options:submenu(menu,@"文档打开方式") key:@"multiTab" labels:@[@"单文档",@"多标签"]
                    values:nil current:self.multiple];
            [self autosaveOptions:menu];
        }
        if (self.home) {
            item(menu,@"文档树",self,@selector(toggleTree:),@"b").state = !self.workspace.hidden;
            if (self.tabURLs.count) item(menu,@"返回文档",self,@selector(resumeDocument:),nil);
            return menu;
        }
        item(menu,self.showingSource ? @"切换到预览" : @"编辑 Markdown 源码",self,@selector(toggleSource:),@"e");
        item(menu,@"返回首页",self,@selector(showHome:),@"H");
        [menu addItem:NSMenuItem.separatorItem];
        [self options:submenu(menu,@"正文宽度") key:@"width"
            labels:@[@"窄    600 px",@"标准    760 px",@"宽    960 px",@"全宽"]
            values:@[@600,@760,@960,@2200] current:[self.defaults integerForKey:@"customWidth"] ? -1 :
                ([self.defaults integerForKey:@"width"] ?: 760)];
        [self toggle:menu title:@"纸张模式" key:@"paper" inverted:NO];
        [menu addItem:NSMenuItem.separatorItem];
        item(menu,@"文档树",self,@selector(toggleTree:),@"b").state = !self.workspace.hidden;
        [self options:submenu(menu,@"右侧大纲") key:@"outline" labels:@[@"刻度尺",@"常驻大纲",@"隐藏"]
                values:nil current:[self.defaults integerForKey:@"outline"]];
        [self toggle:menu title:@"字数胶囊" key:self.focused ? @"focusStatus" : @"hideStatus" inverted:!self.focused];
        item(menu,@"专注模式",self,@selector(toggleFocus:),@"F").state = self.focused;
        [menu addItem:NSMenuItem.separatorItem];
        [self themeOptions:menu];
        if (command == JMDMore) {
            [menu addItem:NSMenuItem.separatorItem];
            item(menu,@"拷贝 Markdown 源码",self,@selector(copySource:),@"C");
            item(menu,@"关于 JustMD",NSApp,@selector(orderFrontStandardAboutPanel:),nil);
        }
    }
    return menu;
}
@end
