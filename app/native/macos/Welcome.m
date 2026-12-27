#import "Welcome.h"

typedef NS_ENUM(NSInteger, JMDHomeAction) { OpenFile, OpenFolder, NewDocument, Recover, ShowRecent, OpenRecent };

@interface JMDHomeButton : NSButton
@property(nonatomic) JMDStyle *style;
@property(nonatomic) BOOL expanded;
@end

@implementation JMDHomeButton {
    BOOL _hovered;
}
- (instancetype)initWithFrame:(NSRect)frame {
    if ((self = [super initWithFrame:frame])) {
        self.bordered = NO;
        self.focusRingType = NSFocusRingTypeNone;
        [self addTrackingArea:[[NSTrackingArea alloc] initWithRect:NSZeroRect
            options:NSTrackingInVisibleRect | NSTrackingActiveInKeyWindow | NSTrackingMouseEnteredAndExited
            owner:self userInfo:nil]];
    }
    return self;
}
- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)becomeFirstResponder { self.needsDisplay = YES; return YES; }
- (BOOL)resignFirstResponder { self.needsDisplay = YES; return YES; }
- (void)mouseEntered:(NSEvent *)event { _hovered = YES; self.needsDisplay = YES; }
- (void)mouseExited:(NSEvent *)event { _hovered = NO; self.needsDisplay = YES; }
- (void)viewDidHide { _hovered = NO; [super viewDidHide]; }
- (void)keyDown:(NSEvent *)event {
    if (event.keyCode == 36 || event.keyCode == 76 || event.keyCode == 49) [self performClick:nil];
    else [(JMDWelcome *)self.target keyDown:event];
}
- (void)drawRect:(NSRect)dirtyRect {
    BOOL focus = self.window.firstResponder == self;
    BOOL active = _hovered || focus || self.expanded || self.highlighted;
    BOOL row = self.tag == OpenRecent, trigger = self.tag == ShowRecent;
    BOOL folder = self.tag == OpenFolder, recover = self.tag == Recover;
    CGFloat width = NSWidth(self.bounds), mid = NSMidY(self.bounds);
    if (active || !(row || trigger)) {
        CGFloat alpha = self.highlighted ? .12 : active ? .075 : .03;
        NSColor *fill = recover ? _style.accent : _style.foreground;
        [[fill colorWithAlphaComponent:alpha+(recover ? .06 : 0)] setFill];
        CGFloat r = row ? 5 : 8;
        NSRect box = self.bounds;
        // The file and folder controls share one silhouette but remain
        // independent buttons for keyboard navigation and VoiceOver.
        if (folder || self.tag == OpenFile) {
            [NSBezierPath clipRect:self.bounds];
            box.size.width += r;
            if (folder) box.origin.x -= r;
        }
        [[NSBezierPath bezierPathWithRoundedRect:box xRadius:r yRadius:r] fill];
        if (folder) {
            [_style.separator setFill];
            NSRectFillUsingOperation(NSMakeRect(0,mid-9,1,18),NSCompositingOperationSourceOver);
        }
        if (focus && !trigger) {
            [[_style.accent colorWithAlphaComponent:.65] setStroke];
            [[NSBezierPath bezierPathWithRoundedRect:NSInsetRect(self.bounds,1,1) xRadius:r yRadius:r] stroke];
        }
    }
    if (folder) {
        [self.cell drawImage:self.image withFrame:NSMakeRect(floor((width-16)/2),mid-8,16,16) inView:self];
        return;
    }
    NSFont *font = [NSFont systemFontOfSize:row ? 12 : trigger ? 14 : 13
                                    weight:row ? NSFontWeightRegular : trigger ? NSFontWeightBold : NSFontWeightMedium];
    NSColor *ink = recover ? _style.accent : row && !active ? _style.secondary : _style.foreground;
    NSMutableParagraphStyle *paragraph = [NSMutableParagraphStyle new];
    paragraph.lineBreakMode = NSLineBreakByTruncatingMiddle;
    NSDictionary *attrs = @{NSFontAttributeName:font,NSForegroundColorAttributeName:ink,
        NSParagraphStyleAttributeName:paragraph,NSUnderlineStyleAttributeName:@(focus && trigger)};
    NSSize label = [self.title sizeWithAttributes:attrs];
    CGFloat x = row || trigger ? 8 : MAX(5,floor((width-label.width-24)/2));
    CGFloat side = trigger ? 10 : row ? 14 : 16;
    NSRect icon = NSMakeRect(trigger ? width-20 : x,mid-side/2,side,side);
    [self.cell drawImage:self.image withFrame:icon inView:self];
    if (!trigger) x += side+8;
    [self.title drawInRect:NSMakeRect(x,round(mid-label.height/2),MAX(0,width-x-(trigger ? 24 : 6)),ceil(label.height))
            withAttributes:attrs];
}
@end

@interface JMDHomeList : NSView
@end
@implementation JMDHomeList
- (BOOL)isFlipped { return YES; }
@end

@implementation JMDWelcome {
    NSImageView *_logo;
    NSTextField *_title, *_version, *_empty;
    JMDHomeButton *_file, *_folder, *_create, *_recover, *_trigger;
    JMDHomeList *_recent, *_list;
    NSScrollView *_scroll;
    NSArray<NSString *> *_paths;
    NSArray<JMDHomeButton *> *_rows;
    BOOL _pinned, _hovered, _dismissed;
}
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstResponder { return YES; }

- (JMDHomeButton *)button:(JMDHomeAction)action title:(NSString *)label icon:(NSString *)icon parent:(NSView *)parent {
    JMDHomeButton *button = [JMDHomeButton new];
    button.title = label;
    button.tag = action;
    button.target = self;
    button.action = @selector(pressed:);
    button.image = [NSImage imageWithSystemSymbolName:icon accessibilityDescription:nil];
    [button setAccessibilityLabel:label];
    [parent addSubview:button];
    return button;
}

- (instancetype)initWithFrame:(NSRect)frame {
    if ((self = [super initWithFrame:frame])) {
        self.wantsLayer = YES;
        _logo = [NSImageView imageViewWithImage:NSApp.applicationIconImage];
        _logo.imageScaling = NSImageScaleProportionallyUpOrDown;
        _title = [NSTextField labelWithString:@"JustMD"];
        NSString *version = [NSBundle.mainBundle objectForInfoDictionaryKey:@"CFBundleShortVersionString"];
        _version = [NSTextField labelWithString:version ?: @""];
        _version.font = [NSFont monospacedSystemFontOfSize:11 weight:NSFontWeightRegular];
        for (NSView *v in @[_logo,_title,_version]) [self addSubview:v];
        _file = [self button:OpenFile title:@"打开文件" icon:@"doc" parent:self];
        _file.toolTip = @"打开 Markdown 文件  ⌘O";
        _folder = [self button:OpenFolder title:@"打开文件夹" icon:@"folder" parent:self];
        _folder.toolTip = @"打开文件夹";
        _create = [self button:NewDocument title:@"新建文档" icon:@"plus" parent:self];
        _create.toolTip = @"新建 Markdown 文档  ⌘N";
        _recover = [self button:Recover title:@"恢复未保存的文档" icon:@"clock.arrow.circlepath" parent:self];
        _recover.hidden = YES;
        _recover.toolTip = @"查看可恢复的文档";
        _recent = [JMDHomeList new];
        [self addSubview:_recent];
        _trigger = [self button:ShowRecent title:@"最近打开" icon:@"chevron.down" parent:_recent];
        _scroll = [NSScrollView new];
        _scroll.hasVerticalScroller = YES;
        _scroll.autohidesScrollers = YES;
        _scroll.drawsBackground = NO;
        _scroll.hidden = YES;
        _list = [JMDHomeList new];
        _list.autoresizingMask = NSViewWidthSizable;
        _list.wantsLayer = YES;
        _scroll.documentView = _list;
        [_recent addSubview:_scroll];
        _empty = [NSTextField labelWithString:@"暂无最近打开的文档"];
        _empty.font = [NSFont systemFontOfSize:12];
        [_list addSubview:_empty];
        // Track the trigger and popup as one region, including the scroller.
        [_recent addTrackingArea:[[NSTrackingArea alloc] initWithRect:NSZeroRect
            options:NSTrackingInVisibleRect | NSTrackingActiveInKeyWindow | NSTrackingMouseEnteredAndExited
            owner:self userInfo:nil]];
    }
    return self;
}

- (void)setRecoveryCount:(NSUInteger)count {
    if (_recoveryCount == count) return;
    _recoveryCount = count;
    if (!count && self.window.firstResponder == _recover) [self.window makeFirstResponder:_create];
    _recover.hidden = count == 0;
    _recover.title = [NSString stringWithFormat:@"恢复未保存的文档（%lu）",count];
    [_recover setAccessibilityLabel:_recover.title];
    self.needsLayout = YES;
}

- (void)updateStyle:(JMDStyle *)style paths:(NSArray<NSString *> *)paths showRecent:(BOOL)show {
    self.layer.backgroundColor = style.background.CGColor;
    _title.textColor = style.foreground;
    _version.textColor = _empty.textColor = style.secondary;
    _list.layer.backgroundColor = style.background.CGColor;
    NSArray *first = paths.count ? [paths subarrayWithRange:NSMakeRange(0,MIN(5,paths.count))] : @[];
    if (![_paths isEqual:first]) {
        if ([_rows containsObject:(id)self.window.firstResponder]) [self.window makeFirstResponder:_trigger];
        for (NSButton *b in _rows) [b removeFromSuperview];
        _paths = first;
        NSMutableArray *items = [NSMutableArray array];
        NSCountedSet *names = [[NSCountedSet alloc] initWithArray:[_paths valueForKey:@"lastPathComponent"]];
        for (NSString *path in _paths) {
            NSString *name = path.lastPathComponent;
            if ([names countForObject:name] > 1) name = path.stringByAbbreviatingWithTildeInPath;
            JMDHomeButton *row = [self button:OpenRecent title:name icon:@"doc.text" parent:_list];
            row.autoresizingMask = NSViewWidthSizable;
            row.toolTip = path;
            [row setAccessibilityHelp:path];
            [items addObject:row];
        }
        _rows = items.copy;
        _empty.hidden = _rows.count > 0;
    }
    for (JMDHomeButton *button in [@[_file,_folder,_create,_recover,_trigger] arrayByAddingObjectsFromArray:_rows]) {
        button.style = style;
        button.contentTintColor = button.tag == Recover ? style.accent :
            button.tag >= ShowRecent || button == _folder ? style.secondary : style.foreground;
        button.needsDisplay = YES;
    }
    if (!show && (self.window.firstResponder == _trigger || [_rows containsObject:(id)self.window.firstResponder]))
        [self.window makeFirstResponder:self];
    _recent.hidden = !show;
    if (!show) [self resetDisclosure];
    self.needsLayout = YES;
}

- (void)layout {
    [super layout];
    CGFloat w = NSWidth(self.bounds), h = NSHeight(self.bounds);
    BOOL compact = h <= 430;
    CGFloat width = MAX(0,MIN(400,w-48)), x = floor((w-width)/2);
    CGFloat logo = compact ? 42 : 60, gap = compact ? 5 : 12;
    CGFloat title = compact ? 30 : 36, actionGap = compact ? 14 : 24, recentGap = compact ? 14 : 27;
    CGFloat recovery = compact ? 42 : 48;
    CGFloat height = logo+gap+title+actionGap+40+(_recent.hidden ? 0 : recentGap+30);
    CGFloat y = MAX(0,floor((h-height)/2));
    // Recovery discovery is asynchronous. Keep the main targets stationary
    // and leave room for two recent rows even when the recovery button appears.
    if (!_recent.hidden) y = MIN(y,MAX(8,h-height-recovery-80));
    CGFloat inset = compact ? -3 : -5; // The app icon includes a transparent margin.
    _logo.frame = NSInsetRect(NSMakeRect(floor((w-logo)/2),y,logo,logo),inset,inset);
    y += logo+gap;
    _title.font = [NSFont systemFontOfSize:compact ? 24 : 28 weight:NSFontWeightSemibold];
    [_title sizeToFit];
    [_version sizeToFit];
    [_title setFrameOrigin:NSMakePoint(round((w-NSWidth(_title.frame))/2),round(y+(title-NSHeight(_title.frame))/2))];
    [_version setFrameOrigin:NSMakePoint(NSMaxX(_title.frame)+6,
        round(NSMinY(_title.frame)+_title.firstBaselineOffsetFromTop-_version.firstBaselineOffsetFromTop))];
    y += title+actionGap;
    CGFloat action = MAX(0,floor((width-10)/2));
    CGFloat folder = MIN(action,action < 148 ? 34 : 42);
    _file.frame = NSMakeRect(x,y,action-folder,40);
    _folder.frame = NSMakeRect(x+action-folder,y,folder,40);
    _create.frame = NSMakeRect(x+width-action,y,action,40);
    y += 40;
    if (!_recover.hidden) {
        y += recovery;
        _recover.frame = NSMakeRect(x,y-36,width,36);
    }
    y += recentGap;
    // The popup does not move the centred brand or buttons on disclosure.
    CGFloat content = MAX(1,_rows.count)*34+4;
    CGFloat popup = _scroll.hidden ? 0 : MAX(0,MIN(content,MIN(h*.36,h-y-38)));
    _recent.frame = NSMakeRect(x,y,width,popup+30);
    _trigger.frame = NSMakeRect(0,0,width,30);
    _scroll.frame = NSMakeRect(0,30,width,popup);
    CGFloat columns = _scroll.contentSize.width;
    _list.frame = NSMakeRect(0,0,columns,content);
    _empty.frame = NSMakeRect(8,9,MAX(0,columns-16),20);
    for (NSUInteger i = 0; i < _rows.count; i++)
        _rows[i].frame = NSMakeRect(0,i*34+2,columns,34);
}

- (void)disclose:(BOOL)open {
    if (_trigger.expanded == open) return;
    _trigger.expanded = open;
    _trigger.image = [NSImage imageWithSystemSymbolName:open ? @"chevron.up" : @"chevron.down"
                              accessibilityDescription:nil];
    [_trigger setAccessibilityExpanded:open];
    _scroll.hidden = !open;
    self.needsLayout = YES;
    [self layoutSubtreeIfNeeded];
    if (open) [_list scrollPoint:NSZeroPoint];
}
- (void)resetDisclosure {
    _hovered = _pinned = _dismissed = NO;
    [self disclose:NO];
}
- (void)viewDidHide {
    [self resetDisclosure];
    [super viewDidHide];
}
- (void)mouseEntered:(NSEvent *)event {
    _hovered = YES;
    if (!_dismissed && !_recent.hidden) [self disclose:YES];
}
- (void)mouseExited:(NSEvent *)event {
    _dismissed = _hovered = NO;
    if (!_pinned && ![_rows containsObject:(id)self.window.firstResponder]) [self disclose:NO];
}
- (BOOL)escape {
    if (!_trigger.expanded) return NO;
    if ([_rows containsObject:(id)self.window.firstResponder]) [self.window makeFirstResponder:_trigger];
    _dismissed = _hovered;
    _pinned = NO;
    [self disclose:NO];
    return YES;
}
- (void)pressed:(JMDHomeButton *)sender {
    switch (sender.tag) {
        case OpenFile:
            if (_onFile) _onFile();
            break;
        case OpenFolder:
            if (_onFolder) _onFolder();
            break;
        case NewDocument:
            if (_onNew) _onNew();
            break;
        case Recover:
            if (_recoveryCount && _onRecover) _onRecover();
            break;
        case ShowRecent:
            if (_pinned) [self escape];
            else { _pinned = YES; [self disclose:YES]; }
            break;
        case OpenRecent: {
            NSUInteger index = [_rows indexOfObject:sender];
            if (index < _paths.count && _onRecent) _onRecent([NSURL fileURLWithPath:_paths[index]]);
            break;
        }
    }
}
- (void)keyDown:(NSEvent *)event {
    if (event.keyCode == 53 && [self escape]) return;
    BOOL tab = event.keyCode == 48, prev = (tab && (event.modifierFlags & NSEventModifierFlagShift)) ||
        event.keyCode == 123 || event.keyCode == 126;
    if (!tab && !prev && event.keyCode != 124 && event.keyCode != 125) { [super keyDown:event]; return; }
    if (self.window.firstResponder == _trigger && event.keyCode == 125 && !_trigger.expanded) {
        _pinned = YES;
        [self disclose:YES];
    }
    NSArray *buttons = @[_file,_folder,_create];
    if (!_recover.hidden) buttons = [buttons arrayByAddingObject:_recover];
    if (!_recent.hidden) buttons = [buttons arrayByAddingObject:_trigger];
    if (_trigger.expanded) buttons = [buttons arrayByAddingObjectsFromArray:_rows];
    NSUInteger index = [buttons indexOfObject:self.window.firstResponder];
    if (index == NSNotFound) index = prev ? 0 : buttons.count-1;
    NSButton *button = buttons[(index+(prev ? buttons.count-1 : 1))%buttons.count];
    [self.window makeFirstResponder:button];
    if (button.tag == OpenRecent) [button scrollRectToVisible:button.bounds];
    else if (!_pinned && !_hovered) [self disclose:NO];
}
@end
