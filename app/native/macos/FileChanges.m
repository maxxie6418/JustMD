#import "FileChanges.h"
#import "Core.h"
#import <sys/stat.h>
#import <fcntl.h>
#import <unistd.h>

static NSData *stamp(NSURL *url) {
    struct stat s;
    if (stat(url.fileSystemRepresentation,&s)) return [NSData data];
    uint64_t fields[] = { s.st_dev, s.st_ino, s.st_size, s.st_mtimespec.tv_sec, s.st_mtimespec.tv_nsec,
        s.st_ctimespec.tv_sec, s.st_ctimespec.tv_nsec };
    return [NSData dataWithBytes:fields length:sizeof(fields)];
}

static void errorText(void *ctx, const uint8_t *bytes, size_t len) {
    [(__bridge NSMutableString *)ctx appendString:[[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding]];
}

@implementation JMDFileWatch {
    NSURL *_url;
    uint64_t _baseline;
    BOOL _running, _ignored;
    NSData *_accepted;
    NSUInteger _session;
    // Accessed on the serial queue only after initialization.
    dispatch_queue_t _queue;
    dispatch_source_t _file, _directory;
    NSData *_stamp;
    NSUInteger _request;
}

// Capture metadata just before reading the document, on the loader queue.
- (instancetype)initWithURL:(NSURL *)url {
    if ((self = [super init])) {
        _url = url;
        _accepted = stamp(url);
        _queue = dispatch_queue_create("JustMD.file-watch",DISPATCH_QUEUE_SERIAL);
    }
    return self;
}

- (dispatch_source_t)observe:(NSURL *)url session:(NSUInteger)session {
    int fd = open(url.fileSystemRepresentation,O_EVTONLY | O_CLOEXEC);
    if (fd < 0) return nil;
    unsigned long flags = DISPATCH_VNODE_DELETE | DISPATCH_VNODE_RENAME | DISPATCH_VNODE_REVOKE |
        DISPATCH_VNODE_WRITE | DISPATCH_VNODE_EXTEND | DISPATCH_VNODE_ATTRIB;
    dispatch_source_t source = dispatch_source_create(DISPATCH_SOURCE_TYPE_VNODE,fd,flags,_queue);
    if (!source) { close(fd); return nil; }
    __weak JMDFileWatch *weak = self;
    dispatch_source_set_event_handler(source, ^{
        JMDFileWatch *owner = weak;
        if (!owner) return;
        NSUInteger request = ++owner->_request;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW,140*NSEC_PER_MSEC),owner->_queue,^{
            if (owner->_request == request) [owner probe:session];
        });
    });
    dispatch_source_set_cancel_handler(source, ^{ close(fd); });
    dispatch_resume(source);
    return source;
}

- (void)probe:(NSUInteger)session {
    if (!_directory) _directory = [self observe:_url.URLByDeletingLastPathComponent session:session];
    NSData *current = stamp(_url);
    BOOL same = [current isEqual:_stamp];
    // Editors often save by renaming a fresh inode over the old one.
    if (!same && _file) { dispatch_source_cancel(_file); _file = nil; }
    if (!_file) _file = [self observe:_url session:session];
    if (same) return;
    _stamp = current;
    NSMutableString *error = [NSMutableString new];
    uint64_t revision = jmd_file_revision(_url.fileSystemRepresentation,(__bridge void *)error,errorText);
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!self->_running || session != self->_session) return;
        self->_accepted = current;
        if (revision != self->_revision) self->_ignored = NO;
        self->_revision = revision;
        self->_error = error.length ? error.copy : nil;
        if (self.onChange) self.onChange();
    });
}
- (void)start:(uint64_t)baseline {
    if (_running) return;
    if (!_baseline) _baseline = _revision = baseline;
    _running = YES;
    NSData *accepted = _accepted;
    NSUInteger session = _session;
    dispatch_async(_queue, ^{
        self->_stamp = accepted;
        [self probe:session];
    });
}
- (void)check {
    if (!_running) return;
    NSUInteger session = _session;
    dispatch_async(_queue, ^{ [self probe:session]; });
}
// A save may discover a conflict before a vnode event arrives. The
// completion runs after probe's result has been delivered on the main queue.
- (void)recheckThen:(dispatch_block_t)completion {
    if (!_running) return;
    NSUInteger session = _session;
    dispatch_async(_queue, ^{
        self->_stamp = nil;
        [self probe:session];
        if (completion) dispatch_async(dispatch_get_main_queue(), ^{
            if (self->_running && session == self->_session) completion();
        });
    });
}
- (void)recheck { [self recheckThen:nil]; }
- (void)resetBaseline:(uint64_t)revision {
    if (!revision) return;
    // Invalidate any pending probes of the pre-save inode. Check the new
    // path immediately in case another writer raced the save completion.
    BOOL resume = _running;
    [self stop];
    _baseline = _revision = revision;
    _ignored = NO;
    _error = nil;
    _accepted = nil;
    if (resume) {
        [self start:revision];
        if (self.onChange) self.onChange();
    }
}
- (BOOL)atBaseline { return _revision == _baseline; }
- (BOOL)changed { return !self.atBaseline && !_ignored; }
- (void)ignore {
    _ignored = YES;
    if (self.onChange) self.onChange();
}
- (void)stop {
    if (!_running) return;
    _running = NO;
    _session++;
    dispatch_async(_queue, ^{
        self->_request++;
        if (self->_file) dispatch_source_cancel(self->_file);
        if (self->_directory) dispatch_source_cancel(self->_directory);
        self->_file = self->_directory = nil;
    });
}
@end

static NSColor *warningInk(JMDStyle *style, BOOL dirty) {
    if (dirty) return style.dark ? [NSColor colorWithSRGBRed:1 green:.56 blue:.55 alpha:1] :
        [NSColor colorWithSRGBRed:.74 green:.14 blue:.14 alpha:1];
    return style.dark ? [NSColor colorWithSRGBRed:1 green:.76 blue:.37 alpha:1] :
        [NSColor colorWithSRGBRed:.62 green:.34 blue:.03 alpha:1];
}
static NSTextField *caption(NSView *view, NSString *text, NSColor *color, CGFloat size, NSFontWeight weight) {
    NSTextField *label = [NSTextField labelWithString:text];
    label.textColor = color;
    label.font = [NSFont systemFontOfSize:size weight:weight];
    label.lineBreakMode = NSLineBreakByTruncatingTail;
    [view addSubview:label];
    return label;
}
static NSButton *action(NSView *view, NSString *title, id target, SEL selector) {
    NSButton *button = [NSButton buttonWithTitle:title target:target action:selector];
    button.bordered = NO;
    button.font = [NSFont systemFontOfSize:12 weight:NSFontWeightMedium];
    button.wantsLayer = YES;
    button.layer.cornerRadius = 6;
    [view addSubview:button];
    return button;
}

@implementation JMDUpdateNotice {
    NSTextField *_message;
    NSView *_dot;
    NSButton *_ignore, *_update, *_details;
}
- (instancetype)initWithFrame:(NSRect)frame {
    if ((self = [super initWithFrame:NSMakeRect(0,0,266,30)])) {
        self.hidden = YES;
        self.wantsLayer = YES;
        self.layer.cornerRadius = 15;
        self.layer.borderWidth = 1;
        _dot = [[NSView alloc] initWithFrame:NSMakeRect(12,11,8,8)];
        _dot.wantsLayer = YES;
        _dot.layer.cornerRadius = 4;
        [self addSubview:_dot];
        _message = caption(self,@"源文件已更新",nil,12,NSFontWeightMedium);
        _message.frame = NSMakeRect(30,7,92,17);
        _update = action(self,@"更新",self,@selector(update:));
        _update.frame = NSMakeRect(117,4,41,22);
        _update.layer.cornerRadius = 11;
        _ignore = action(self,@"忽略",self,@selector(ignore:));
        _ignore.frame = NSMakeRect(160,4,36,22);
        _details = action(self,@"查看详情",self,@selector(details:));
        _details.frame = NSMakeRect(199,4,59,22);
    }
    return self;
}
- (void)updateStyle:(JMDStyle *)style error:(NSString *)error {
    NSColor *ink = warningInk(style,_dirty);
    NSColor *indicator = _dirty ? NSColor.systemRedColor : NSColor.systemOrangeColor;
    self.layer.backgroundColor = [style.background blendedColorWithFraction:.11 ofColor:indicator].CGColor;
    self.layer.borderColor = [ink colorWithAlphaComponent:.24].CGColor;
    _dot.layer.backgroundColor = indicator.CGColor;
    _dot.toolTip = _dirty ? @"重要，当前文档有未保存的修改" : @"需留意";
    _message.textColor = _ignore.contentTintColor = _details.contentTintColor = ink;
    _update.layer.backgroundColor = ink.CGColor;
    _update.contentTintColor = style.background;
    _message.stringValue = error ? @"源文件不可用" : @"源文件已更新";
    [self setAccessibilityLabel:[NSString stringWithFormat:@"%@，%@",_dot.toolTip,_message.stringValue]];
    _message.toolTip = error;
    _update.hidden = error != nil;
    _update.toolTip = _dirty ? @"确认后将丢弃当前修改，显示源文件版本" : @"显示源文件的新版本";
    _ignore.toolTip = _dirty ? @"保留当前修改，保存时仍会检查冲突" : @"忽略这次更新";
}
- (void)ignore:(id)sender { if (_onIgnore) _onIgnore(); }
- (void)update:(id)sender { if (_onUpdate) _onUpdate(); }
- (void)details:(id)sender { if (_onDetails) _onDetails(); }
@end

@interface JMDPreviewPair : NSObject
@property(nonatomic) NSString *left, *right;
@end
@implementation JMDPreviewPair
@end
static void leftText(void *ctx, const uint8_t *bytes, size_t len) {
    ((__bridge JMDPreviewPair *)ctx).left = [[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding];
}
static void rightText(void *ctx, const uint8_t *bytes, size_t len) {
    ((__bridge JMDPreviewPair *)ctx).right = [[NSString alloc] initWithBytes:bytes length:len encoding:NSUTF8StringEncoding];
}

@interface JMDComparisonSheet : NSWindow
@end
@implementation JMDComparisonSheet
- (BOOL)canBecomeKeyWindow { return YES; }
@end

// The sheet owns a frozen pair. Subsequent events enable explicit refresh,
// never silently replacing the version someone is inspecting.
@implementation JMDComparison {
    NSURL *_url;
    JMDFileWatch *_watch;
    NSString *_original;
    BOOL _source;
    uint64_t _revision;
    NSUInteger _generation;
    NSTextField *_banner;
    NSButton *_refresh, *_ignore, *_update, *_overwrite, *_saveCopy;
    NSTextView *_left, *_right;
    JMDStyle *_style;
}
- (NSTextView *)column:(NSRect)frame title:(NSString *)title ink:(NSColor *)ink {
    NSView *view = _sheet.contentView;
    NSTextField *label = caption(view,title,ink,13,NSFontWeightSemibold);
    label.frame = NSMakeRect(frame.origin.x+2,NSMaxY(frame)+7,frame.size.width-4,19);
    NSScrollView *scroll = [NSTextView scrollableTextView];
    scroll.frame = frame;
    scroll.hasVerticalScroller = YES;
    scroll.wantsLayer = YES;
    scroll.layer.cornerRadius = 9;
    scroll.layer.borderWidth = 1;
    scroll.layer.borderColor = [ink colorWithAlphaComponent:.21].CGColor;
    NSTextView *text = scroll.documentView;
    text.editable = NO;
    text.textContainerInset = NSMakeSize(7,12);
    text.backgroundColor = scroll.backgroundColor = [_style.background blendedColorWithFraction:.045 ofColor:ink];
    [text setAccessibilityLabel:title];
    [view addSubview:scroll];
    return text;
}
- (void)showIn:(NSWindow *)window url:(NSURL *)url watch:(JMDFileWatch *)watch
        style:(JMDStyle *)style text:(NSString *)original source:(BOOL)source {
    _url = url;
    _watch = watch;
    _original = original.copy;
    _source = source;
    _style = style;
    CGFloat w = MIN(876,MAX(382,NSWidth(window.frame)-36));
    CGFloat h = MIN(534,MAX(300,NSHeight(window.frame)-52));
    _sheet = [[JMDComparisonSheet alloc] initWithContentRect:NSMakeRect(0,0,w,h) styleMask:NSWindowStyleMaskBorderless
        backing:NSBackingStoreBuffered defer:NO];
    _sheet.releasedWhenClosed = NO;
    _sheet.appearance = window.appearance;
    _sheet.backgroundColor = style.background;
    NSView *v = _sheet.contentView;
    v.wantsLayer = YES;
    BOOL important = _conflict || _dirty;
    NSColor *ink = warningInk(style,important);
    NSView *dot = [[NSView alloc] initWithFrame:NSMakeRect(20,h-31,9,9)];
    dot.wantsLayer = YES;
    dot.layer.cornerRadius = 4.5;
    dot.layer.backgroundColor = (important ? NSColor.systemRedColor : NSColor.systemOrangeColor).CGColor;
    dot.toolTip = important ? @"重要" : @"需留意";
    [v addSubview:dot];
    NSString *heading = _conflict ? @"源文件已变化，保存前请确认" : @"外部应用已修改当前文档";
    NSTextField *title = caption(v,heading,ink,16,NSFontWeightSemibold);
    title.frame = NSMakeRect(36,h-38,w-84,22);
    NSTextField *name = caption(v,url.lastPathComponent,style.secondary,12,NSFontWeightRegular);
    name.frame = NSMakeRect(18,h-59,w-36,17);
    name.toolTip = url.path;
    NSButton *close = action(v,@"",self,@selector(closeSheet:));
    close.image = [NSImage imageWithSystemSymbolName:@"xmark" accessibilityDescription:@"关闭"];
    close.contentTintColor = style.secondary;
    close.frame = NSMakeRect(w-42,h-39,26,26);
    close.keyEquivalent = @"\e";
    close.toolTip = @"关闭并保留当前内容（Esc）";
    CGFloat half = floor((w-48)/2);
    BOOL compact = important && w < 600;
    CGFloat bottom = compact ? 94 : 64;
    _left = [self column:NSMakeRect(18,bottom,half,h-98-bottom)
        title:_dirty ? @"当前修改（未保存）" : @"当前显示" ink:style.accent];
    NSColor *green = style.dark ? [NSColor colorWithSRGBRed:.40 green:.82 blue:.59 alpha:1] :
        [NSColor colorWithSRGBRed:.08 green:.45 blue:.29 alpha:1];
    _right = [self column:NSMakeRect(30+half,bottom,half,h-98-bottom) title:@"源文件版本" ink:green];
    _banner = caption(v,@"",ink,12,NSFontWeightMedium);
    // In a compact sheet, the hint and refresh action get their own row.
    CGFloat edge = compact ? w-18 : w-(_conflict ? 288 : 176);
    CGFloat row = compact ? 51 : 14;
    _banner.frame = NSMakeRect(17,row+7,edge-88,18);
    _refresh = action(v,@"刷新对比",self,@selector(refreshSheet:));
    _refresh.frame = NSMakeRect(edge-68,row,68,32);
    _refresh.contentTintColor = style.accent;
    if (_conflict) {
        _update = action(v,@"抛弃当前",self,@selector(update:));
        _update.frame = NSMakeRect(w-280,14,78,32);
        _update.contentTintColor = ink;
        _update.toolTip = @"放弃当前未保存的修改，改用右侧源文件版本";
        _overwrite = action(v,@"覆盖更新",self,@selector(overwrite:));
        _overwrite.frame = NSMakeRect(w-192,14,86,32);
        _overwrite.contentTintColor = style.background;
        _overwrite.layer.backgroundColor = style.accent.CGColor;
        _saveCopy = action(v,@"另存为",self,@selector(saveCopy:));
        _saveCopy.frame = NSMakeRect(w-96,14,78,32);
        _saveCopy.contentTintColor = style.foreground;
        _saveCopy.toolTip = @"将当前修改另存为新文件，保留原文件和当前窗口";
        for (NSButton *button in @[_update,_saveCopy]) {
            button.layer.borderWidth = 1;
            button.layer.borderColor = style.separator.CGColor;
        }
    } else {
        _ignore = action(v,@"忽略",self,@selector(ignore:));
        _ignore.contentTintColor = style.secondary;
        _ignore.frame = NSMakeRect(w-175,14,52,32);
        _update = action(v,@"更新内容显示",self,@selector(update:));
        _update.frame = NSMakeRect(w-115,14,97,32);
        _update.layer.backgroundColor = style.accent.CGColor;
        _update.contentTintColor = style.background;
    }
    [window beginSheet:_sheet completionHandler:nil];
    [self refresh];
}
- (void)fill:(NSTextView *)view text:(NSString *)text ink:(NSColor *)ink {
    NSMutableParagraphStyle *p = [NSMutableParagraphStyle new];
    p.lineSpacing = 5;
    NSDictionary *attrs = @{NSFontAttributeName:[NSFont monospacedSystemFontOfSize:12 weight:NSFontWeightRegular],
        NSForegroundColorAttributeName:_style.foreground,NSParagraphStyleAttributeName:p};
    NSMutableAttributedString *body = [[NSMutableAttributedString alloc] initWithString:text attributes:attrs];
    [text enumerateSubstringsInRange:NSMakeRange(0,text.length) options:NSStringEnumerationByLines
        usingBlock:^(NSString *s, NSRange r, NSRange enclosing, BOOL *stop) {
            if ([s rangeOfString:@"^ *[0-9]+ [−+] " options:NSRegularExpressionSearch].location != NSNotFound)
                [body addAttribute:NSBackgroundColorAttributeName value:[ink colorWithAlphaComponent:.19] range:r];
        }];
    [view.textStorage setAttributedString:body];
    [view scrollToBeginningOfDocument:nil];
}
- (void)refresh {
    if (!_sheet) return;
    NSUInteger generation = ++_generation;
    _revision = 0;
    _ready = _stale = NO;
    _refresh.hidden = YES;
    _ignore.enabled = _update.enabled = _overwrite.enabled = NO;
    _update.alphaValue = _overwrite.alphaValue = .45;
    _banner.stringValue = @"";
    NSString *text = _original;
    NSURL *url = _url;
    BOOL source = _source;
    __weak JMDComparison *weak = self;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0), ^{
        NSData *bytes = [text dataUsingEncoding:NSUTF8StringEncoding];
        JMDPreviewPair *pair = [JMDPreviewPair new];
        uint64_t revision = jmd_compare_file(url.fileSystemRepresentation,(JMDBytes){bytes.bytes,bytes.length},
            source,(__bridge void *)pair,leftText,rightText,rightText);
        dispatch_async(dispatch_get_main_queue(), ^{
            JMDComparison *owner = weak;
            if (!owner || owner->_generation != generation) return;
            // A change might have arrived during diff generation. Validate
            // this exact revision before allowing either destructive action.
            [owner->_watch recheckThen:^{
                JMDComparison *sheet = weak;
                if (sheet && sheet->_generation == generation) [sheet present:pair revision:revision];
            }];
        });
    });
}
- (void)present:(JMDPreviewPair *)pair revision:(uint64_t)revision {
    _revision = revision;
    _ready = YES;
    [self fill:_left text:pair.left ?: @"当前窗口仍保留原有内容。" ink:_style.accent];
    [self fill:_right text:pair.right ?: @"" ink:NSColor.systemGreenColor];
    [self revisionChanged];
}
- (void)revisionChanged {
    if (!_ready) return;
    _stale = _revision != _watch.revision;
    // Ignoring a notice only hides the pill. A manual save still requires
    // the same version check, even if the user ignored this precise revision.
    BOOL restored = _watch.atBaseline;
    BOOL valid = !_stale && _revision != 0;
    _refresh.hidden = valid;
    _ignore.enabled = !_stale && !restored;
    _update.enabled = valid && !restored;
    _update.alphaValue = _update.enabled ? 1 : .45;
    _overwrite.enabled = valid;
    _overwrite.alphaValue = valid ? 1 : .45;
    _overwrite.title = restored && valid ? @"保存当前" : @"覆盖更新";
    _overwrite.toolTip = restored && valid ? @"将当前修改保存到源文件" : @"使用当前修改覆盖右侧源文件版本";
    if (_stale) _banner.stringValue = @"源文件再次变化";
    else if (!_revision) _banner.stringValue = _conflict ? @"无法读取源文件，可另存为副本" : @"无法读取源文件";
    else if (restored) _banner.stringValue = @"源文件已恢复";
    else if (_conflict) _banner.stringValue = @"如需保留两个版本，请选择「另存为」。";
    else _banner.stringValue = _dirty ? @"更新将丢弃当前未保存的修改。" : @"";
}
- (void)refreshSheet:(id)sender { [self refresh]; }
- (void)ignore:(id)sender { if (_ready && _ignore.enabled && _onIgnore) _onIgnore(); }
- (void)update:(id)sender { if (_ready && _update.enabled && _onUpdate) _onUpdate(); }
- (void)overwrite:(id)sender { if (_ready && _overwrite.enabled && _onOverwrite) _onOverwrite(); }
- (void)saveCopy:(id)sender { if (_sheet && _saveCopy.enabled && _onCopy) _onCopy(); }
- (void)closeSheet:(id)sender {
    if (!_sheet) return;
    [self close];
    if (_onClose) _onClose();
}
- (void)close {
    _generation++;
    _ready = _stale = NO;
    _revision = 0;
    [_sheet.sheetParent endSheet:_sheet];
    _sheet = nil;
    _original = nil;
    _left = _right = nil;
    _watch = nil;
}
@end
