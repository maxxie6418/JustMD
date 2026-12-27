// Same TextKit viewport and rendering code for synchronous C2 and batched C3.
#import "Reader.h"
#import "mac_lab.h"
#import <CommonCrypto/CommonDigest.h>
#include <algorithm>
#include <string>
#include <vector>
#include <utility>
#include <fcntl.h>

namespace {
constexpr size_t rowsPerPage = 64;
constexpr CGFloat margin = 28;

// The full path stores all styled UTF-8 runs, the fast path just the prefix.
// Each eligible C3 block emits exactly one line. Complex blocks use full output.
struct Runs {
    struct Run { uint32_t start, length, style; };
    std::string bytes;
    std::vector<Run> spans;
    std::vector<size_t> starts{0};

    static void add(void *context, const uint8_t *s, size_t n, uint32_t flags) {
        if (!n) return;
        auto &r = *static_cast<Runs *>(context);
        r.spans.push_back({uint32_t(r.bytes.size()), uint32_t(n), flags});
        r.bytes.append((const char *)s, n);
        if (s[n-1] == '\n') r.starts.push_back(r.spans.size());
    }
    size_t rows() const { return starts.size() - 1 + (starts.back() != spans.size()); }

    NSAttributedString *render(size_t row, size_t count) const {
        NSMutableAttributedString *body = [NSMutableAttributedString new];
        const size_t end = row + count < starts.size() ? starts[row + count] : spans.size();
        [body beginEditing];
        for (size_t i = starts.at(row); i < end; ++i) {
            const auto &span = spans[i];
            NSString *s = [[NSString alloc] initWithBytes:bytes.data()+span.start
                length:span.length encoding:NSUTF8StringEncoding];
            [body appendAttributedString:[[NSAttributedString alloc] initWithString:s
                attributes:attributes(span.style)]];
        }
        [body endEditing];
        return body;
    }
};

using TextPosition = std::pair<size_t, NSUInteger>; // page number and UTF-16 index
NSString *digest(NSData *bytes) {
    uint8_t hash[CC_SHA256_DIGEST_LENGTH];
    CC_SHA256(bytes.bytes, (CC_LONG)bytes.length, hash);
    NSMutableString *s = [NSMutableString string];
    for (auto byte : hash) [s appendFormat:@"%02x", byte];
    return s;
}
}

@interface Page : NSObject
@property(nonatomic) NSTextView *text;
@property(nonatomic) CGFloat height;
@end
@implementation Page
@end

@interface Canvas : NSView {
@public
    Runs prefix;
    BOOL pending;
@private
    size_t rows;
    std::vector<CGFloat> tops;
    NSMutableDictionary<NSNumber *,Page *> *mounted;
    TextPosition anchor, focus;
    BOOL queuedEnd, queuedSelect, syncing;
    CGFloat column;
}
- (void)showRows:(size_t)count;
- (void)sync;
- (void)check;
@end

@implementation Canvas
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstResponder { return YES; }
- (NSView *)hitTest:(NSPoint)p {
    return [super hitTest:p] ? self : nil;
}
- (NSAttributedString *)content:(size_t)page {
    size_t first = page * rowsPerPage;
    size_t count = std::min(rowsPerPage, rows-first);
    if (first + count <= prefix.rows()) return prefix.render(first, count);
    Runs buffer;
    mac_range(first, count, &buffer, Runs::add);
    return buffer.render(0, count);
}
- (Page *)mount:(size_t)i {
    Page *page = mounted[@(i)];
    if (page) return page;
    page = [Page new];
    NSTextView *text = [[NSTextView alloc] initWithFrame:NSMakeRect(0,0,column,1)];
    text.editable = NO;
    text.selectable = YES;
    text.drawsBackground = NO;
    text.textContainer.lineFragmentPadding = 0;
    text.textContainerInset = NSZeroSize;
    text.textContainer.containerSize = NSMakeSize(column, CGFLOAT_MAX);
    [text.textStorage setAttributedString:[self content:i]];
    [text.layoutManager ensureLayoutForTextContainer:text.textContainer];
    NSRect used = [text.layoutManager usedRectForTextContainer:text.textContainer];
    // Exclude the final empty insertion line. Include paragraph spacing at page edges.
    page.height = MAX(1, ceil(NSMaxY(used)) + 10);
    page.text = text;
    mounted[@(i)] = page;
    [self addSubview:text];
    CGFloat delta = page.height - (tops[i+1] - tops[i]);
    if (delta) for (size_t j=i+1; j<tops.size(); ++j) tops[j] += delta;
    return page;
}
- (void)showRows:(size_t)count {
    // Recreate only the last partial page when the background session arrives.
    size_t keep = rows / rowsPerPage;
    rows = count;
    if (!mounted) mounted = [NSMutableDictionary dictionary];
    if (mounted[@(keep)]) {
        [mounted[@(keep)].text removeFromSuperview];
        [mounted removeObjectForKey:@(keep)];
    }
    tops.resize(keep+1, margin);
    for (size_t i=keep*rowsPerPage; i<rows; i+=rowsPerPage)
        tops.push_back(tops.back() + 38*std::min(rowsPerPage, rows-i));
    [self sync];
    if (!pending && queuedEnd) [self scrollToEndOfDocument:nil];
    if (!pending && queuedSelect) [self selectAll:nil];
}
- (size_t)pageAt:(CGFloat)y {
    if (tops.size() <= 1 || y <= tops.front()) return 0;
    return std::min(tops.size()-2, size_t(std::upper_bound(tops.begin(), tops.end(), y)-tops.begin()-1));
}
- (NSRange)rangeOn:(size_t)i length:(NSUInteger)len {
    auto a = std::min(anchor, focus), b = std::max(anchor, focus);
    if (i < a.first || i > b.first) return NSMakeRange(0,0);
    NSUInteger from = i == a.first ? MIN(a.second,len) : 0;
    NSUInteger to = i == b.first ? MIN(b.second,len) : len;
    return NSMakeRange(from, to-from);
}
- (void)paintSelection {
    for (NSNumber *key in mounted) {
        NSTextView *t = mounted[key].text;
        t.selectedRange = [self rangeOn:key.unsignedLongValue length:t.string.length];
    }
}
- (void)sync {
    if (syncing || tops.empty()) return;
    syncing = YES;
    NSClipView *clip = self.enclosingScrollView.contentView;
    NSRect rect = clip.bounds;
    CGFloat width = MIN(760, MAX(50, rect.size.width-48));
    if (column != width) {
        column = width;
        for (Page *page in mounted.allValues) [page.text removeFromSuperview];
        [mounted removeAllObjects];
    }
    CGFloat y = MAX(0, rect.origin.y);
    size_t first = [self pageAt:y], limit = first;
    if (rows) {
        [self mount:first];
        // Resolve overestimated heights before deciding which following pages fit.
        y = MIN(y,MAX(tops[first],tops[first+1]-1));
        while (limit+1 < tops.size() && tops[limit] < y+rect.size.height+440) {
            [self mount:limit];
            ++limit;
        }
    }
    for (NSNumber *key in mounted.allKeys) {
        size_t i = key.unsignedLongValue;
        Page *page = mounted[key];
        if (i < first || i >= limit) {
            [page.text removeFromSuperview];
            [mounted removeObjectForKey:key];
        } else {
            page.text.frame = NSMakeRect(floor((rect.size.width-column)/2), tops[i], column, page.height);
        }
    }
    [self setFrameSize:NSMakeSize(rect.size.width,MAX(rect.size.height, tops.back()+margin))];
    if (y != rect.origin.y) [self scrollPoint:NSMakePoint(0,y)];
    [self paintSelection];
    syncing = NO;
}
- (void)scrollToEndOfDocument:(id)sender {
    queuedEnd = pending;
    if (!rows) return;
    [self mount:tops.size()-2];
    [self setFrameSize:NSMakeSize(self.frame.size.width, MAX(self.visibleRect.size.height, tops.back()+margin))];
    // A short last page exposes the preceding page. Its first actual measurement
    // can shift the bottom away from the old estimate, so reanchor after mounting.
    for (int attempt=0; attempt<3; ++attempt) {
        [self scrollPoint:NSMakePoint(0,MAX(0,tops.back()+margin-self.visibleRect.size.height))];
        [self sync];
        if (NSMaxY(self.visibleRect) >= self.frame.size.height - 1) break;
    }
}
- (void)scrollToBeginningOfDocument:(id)sender {
    queuedEnd = NO;
    [self scrollPoint:NSZeroPoint];
    [self sync];
}
- (void)keyDown:(NSEvent *)event {
    BOOL cmd = (event.modifierFlags & NSEventModifierFlagCommand) != 0;
    CGFloat step = MAX(40,self.visibleRect.size.height-40);
    switch (event.keyCode) {
        case 115: [self scrollToBeginningOfDocument:nil]; return;
        case 119: [self scrollToEndOfDocument:nil]; return;
        case 126: if (cmd) { [self scrollToBeginningOfDocument:nil]; return; } step=-38; break;
        case 125: if (cmd) { [self scrollToEndOfDocument:nil]; return; } step=38; break;
        case 116: step=-step; break;
        case 121: break;
        default: [super keyDown:event]; return;
    }
    [self scrollPoint:NSMakePoint(0,self.visibleRect.origin.y + step)];
}
- (TextPosition)pointFor:(NSEvent *)event {
    if (!rows) return {};
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    size_t i = [self pageAt:MAX(0,MIN(p.y,tops.back()))];
    NSTextView *text = [self mount:i].text;
    return {i,[text characterIndexForInsertionAtPoint:[text convertPoint:p fromView:self]]};
}
- (void)mouseDown:(NSEvent *)event {
    [self.window makeFirstResponder:self];
    queuedSelect = NO;
    anchor = focus = [self pointFor:event];
    [self paintSelection];
}
- (void)mouseDragged:(NSEvent *)event {
    [self autoscroll:event];
    focus = [self pointFor:event];
    [self paintSelection];
}
- (void)selectAll:(id)sender {
    queuedSelect = pending;
    anchor = {0,0};
    focus = {rows ? tops.size()-2 : 0, NSUIntegerMax};
    [self paintSelection];
}
- (NSString *)selection {
    if (!rows || anchor == focus) return @"";
    NSMutableString *out = [NSMutableString new];
    for (size_t i=std::min(anchor, focus).first; i<=std::max(anchor, focus).first; ++i) {
        @autoreleasepool {
            NSString *s = [self content:i].string;
            [out appendString:[s substringWithRange:[self rangeOn:i length:s.length]]];
        }
    }
    return out;
}
- (void)copy:(id)sender {
    if (queuedSelect) { NSBeep(); return; }
    NSString *s = [self selection];
    if (!s.length) return;
    [NSPasteboard.generalPasteboard clearContents];
    [NSPasteboard.generalPasteboard setString:s forType:NSPasteboardTypeString];
}
- (void)check {
    [self selectAll:nil];
    NSString *all = [self selection];
    std::swap(anchor,focus);
    if (![all isEqualToString:[self selection]]) abort();
    anchor = focus = {0,0};
    [self paintSelection];
    NSMutableArray *hashes = [NSMutableArray array];
    for (size_t i : {size_t(0),(tops.size()-2)/2,tops.size()-2}) {
        if (i == tops.size()-2) [self scrollToEndOfDocument:nil];
        else {
            [self scrollPoint:NSMakePoint(0, tops[i])];
            [self sync];
        }
        NSTextView *t = mounted[@(i)].text;
        if (!t || !NSIntersectsRect(self.visibleRect, t.frame)) abort();
        NSRect rect = NSMakeRect(0,0,column,MIN(t.frame.size.height,500));
        if (i == tops.size()-2) rect.origin.y = MAX(0,t.frame.size.height-500);
        NSBitmapImageRep *rep = [t bitmapImageRepForCachingDisplayInRect:rect];
        [t cacheDisplayInRect:rect toBitmapImageRep:rep];
        [hashes addObject:digest([rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}])];
    }
    [self scrollToBeginningOfDocument:nil];
    if (self.visibleRect.origin.y > 1) abort();
    fprintf(stderr,"CHECK %s %lu %s\n",digest([all dataUsingEncoding:NSUTF8StringEncoding]).UTF8String,
            (unsigned long)all.length, [hashes componentsJoinedByString:@"/"].UTF8String);
}
@end

@interface LabReader : Reader
@property(nonatomic) Canvas *canvas;
@property(nonatomic) uint64_t generation;
@property(nonatomic) dispatch_source_t watcher;
- (void)accept:(uint64_t)generation;
@end

static void readyCallback(uint64_t generation) {
    dispatch_async(dispatch_get_main_queue(), ^{
        [(LabReader *)NSApp.delegate accept:generation];
    });
}

@implementation LabReader
- (void)windowDidResize:(NSNotification *)note { [self.canvas sync]; }
- (void)boundsChanged:(NSNotification *)note { [self.canvas sync]; }
- (void)watch:(NSURL *)url {
    if (self.watcher) dispatch_source_cancel(self.watcher);
    int fd = open(url.fileSystemRepresentation, O_EVTONLY);
    if (fd < 0) return;
    self.watcher = dispatch_source_create(DISPATCH_SOURCE_TYPE_VNODE, fd,
        DISPATCH_VNODE_WRITE | DISPATCH_VNODE_DELETE | DISPATCH_VNODE_RENAME, dispatch_get_main_queue());
    __weak LabReader *reader = self;
    uint64_t current = self.generation;
    dispatch_source_set_event_handler(self.watcher, ^{
        if (current == reader.generation)
            reader.window.title = [url.lastPathComponent stringByAppendingString:@" · 文件已更改，请重新打开"];
    });
    dispatch_source_set_cancel_handler(self.watcher, ^{ close(fd); });
    dispatch_resume(self.watcher);
    // Isolated lab history. Never update the installed reader's recent files.
    NSURL *dir = [NSFileManager.defaultManager URLsForDirectory:NSApplicationSupportDirectory
                                                     inDomains:NSUserDomainMask].firstObject;
    dir = [dir URLByAppendingPathComponent:@"app.justmd.mac-index-lab"];
    [NSFileManager.defaultManager createDirectoryAtURL:dir withIntermediateDirectories:YES attributes:nil error:NULL];
    NSURL *recent = [dir URLByAppendingPathComponent:@"recent.plist"];
    NSMutableArray *paths = [NSMutableArray arrayWithContentsOfURL:recent] ?: [NSMutableArray array];
    [paths removeObject:url.path];
    [paths insertObject:url.path atIndex:0];
    while (paths.count > 5) [paths removeLastObject];
    [paths writeToURL:recent atomically:YES];
}
- (void)accept:(uint64_t)generation {
    if (self.generation != generation) return;
    size_t rows = mac_accept();
    if (!rows) return;
    self.canvas->pending = NO;
    [self.canvas showRows:rows];
    mark("ready");
    [self checkIfNeeded];
}
- (void)checkIfNeeded {
    if (getenv("JUSTMD_SCROLL_CHECK")) {
        Canvas *view = self.canvas;
        if (NSMaxY(view.visibleRect) < view.frame.size.height - 2) exit(6);
        mark("end");
        [view scrollToBeginningOfDocument:nil];
        if (view.visibleRect.origin.y > 1) exit(7);
        mark("top");
        [NSApp terminate:nil];
    }
    if (getenv("JUSTMD_CHECK")) {
        [self.canvas check];
        [NSApp terminate:nil];
    }
}
- (void)openURL:(NSURL *)url {
    bool c3 = !getenv("JUSTMD_C3") || strcmp(getenv("JUSTMD_C3"),"0");
    Canvas *view = [Canvas new];
    mark("request");
    uint32_t mode = url.isFileURL ? mac_start(url.fileSystemRepresentation, c3, &view->prefix,
                                Runs::add, self.generation+1, readyCallback) : 0;
    if (!mode) {
        if (getenv("JUSTMD_PROBE")) exit(2);
        NSAlert *alert = [NSAlert new];
        alert.messageText = @"请选择可读取的 UTF-8 Markdown 文件，实验版上限 128 MiB。";
        [alert runModal];
        if (!self.window) [NSApp terminate:nil];
        return;
    }
    self.generation++;
    [self watch:url];
    view->pending = mode == 2;
    mark(mode == 2 ? "fast" : c3 ? "fallback" : "full");
    mark("response");
    if (!view->pending) mark("ready");
    if (!self.window) {
        self.window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,1000,700)
            styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskResizable|NSWindowStyleMaskMiniaturizable
            backing:NSBackingStoreBuffered defer:NO];
        self.window.releasedWhenClosed = NO;
        self.window.minSize = NSMakeSize(360,340);
        self.window.delegate = self;
        [self.window center];
        NSScrollView *scroll = [NSScrollView new];
        scroll.hasVerticalScroller = YES;
        scroll.backgroundColor = NSColor.textBackgroundColor;
        self.window.contentView = scroll;
        scroll.contentView.postsBoundsChangedNotifications = YES;
        [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(boundsChanged:)
            name:NSViewBoundsDidChangeNotification object:scroll.contentView];
    }
    self.window.title = url.lastPathComponent;
    self.canvas = view;
    NSScrollView *scroll = (NSScrollView *)self.window.contentView;
    scroll.documentView = view;
    [scroll layoutSubtreeIfNeeded];
    if (mode == 2 && mac_prefix_count() != view->prefix.rows()) {
        // A future parser change could invalidate the one-block-per-line assumption.
        // Use the synchronous path before exposing a misaligned selection.
        if (getenv("JUSTMD_PROBE")) exit(3);
        view->prefix = Runs{};
        if (!mac_start(url.fileSystemRepresentation, false, &view->prefix,
                       Runs::add, self.generation+1, readyCallback)) return;
        self.generation++;
        view->pending = NO;
    }
    [view showRows:view->prefix.rows()];
    [view scrollToBeginningOfDocument:nil];
    [scroll layoutSubtreeIfNeeded];
    if (getenv("JUSTMD_PROBE") && !getenv("JUSTMD_CHECK")) {
        NSTextView *first = (NSTextView *)view.subviews.firstObject;
        if (![first.string hasPrefix:@"JustMD Probe"] ||
            !NSIntersectsRect(view.visibleRect, first.frame) ||
            view.frame.size.height <= view.visibleRect.size.height) exit(4);
    }
    mark("layout");
    [self.window makeKeyAndOrderFront:nil];
    [self.window makeFirstResponder:view];
    [self.window displayIfNeeded];
    mark("ordered");
    if (getenv("JUSTMD_SCROLL_CHECK")) {
        [view scrollPoint:NSMakePoint(0, 160)];
        if (view.visibleRect.origin.y < 150) exit(5);
        mark("scroll");
        [view scrollToEndOfDocument:nil];
    }
    dispatch_async(dispatch_get_main_queue(), ^{
        mark(self.window.occlusionState & NSWindowOcclusionStateVisible ? "visible" : "hidden");
        if (view == self.canvas && mode != 2) [self checkIfNeeded];
    });
}
@end
