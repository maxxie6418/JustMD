#import "ReaderController.h"
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <WebKit/WebKit.h>
#include <math.h>
#import "bridge/Reader.h"

typedef void (^JMDReply)(id value, NSString *error);

@interface JMDPart : NSObject
@property(nonatomic, copy) NSString *text;
@end
@implementation JMDPart
@end

static void receive(void *context, const uint8_t *pointer, size_t count) {
    JMDPart *part = (__bridge JMDPart *)context;
    part.text = count ? [[NSString alloc] initWithBytes:pointer length:count encoding:NSUTF8StringEncoding] : @"";
}

// Each outstanding chunk request holds the same immutable snapshot until the
// background call completes. No reader owns a provider URL or a file handle.
@interface JMDSnapshot : NSObject
@property(nonatomic) JMDAttachment *document;
@property(nonatomic, copy) NSString *name;
- (NSString *)chunk:(NSUInteger)index;
@end

@implementation JMDSnapshot
- (NSString *)chunk:(NSUInteger)index {
    JMDPart *part = [JMDPart new];
    jmd_ios_chunk(_document,index,(__bridge void *)part,receive);
    return part.text;
}
- (void)dealloc { jmd_ios_release(_document); }
@end

// WKUserContentController retains its message handler. Forward weakly so a
// dismissed share sheet can release the web view and its outstanding sessions.
@interface JMDMessages : NSObject <WKScriptMessageHandlerWithReply>
@property(nonatomic, weak) id<WKScriptMessageHandlerWithReply> receiver;
@end
@implementation JMDMessages
- (void)userContentController:(WKUserContentController *)controller didReceiveScriptMessage:(WKScriptMessage *)message
                 replyHandler:(JMDReply)reply {
    id<WKScriptMessageHandlerWithReply> target = self.receiver;
    if (target) [target userContentController:controller didReceiveScriptMessage:message replyHandler:reply];
    else reply(nil,@"阅读会话已关闭。");
}
@end

@interface JMDReaderController () <UIDocumentPickerDelegate, WKScriptMessageHandlerWithReply, WKNavigationDelegate>
@end

@implementation JMDReaderController {
    WKWebView *_reader;
    NSURL *_shell;
    NSOperationQueue *_worker;
    NSMutableDictionary<NSNumber *, JMDSnapshot *> *_sessions;
    uint32_t _ticket;
    NSUInteger _request;
    JMDReply _picker;
    NSDictionary *_received;
    NSString *_failure;
    NSProgress *_provider;
    BOOL _finished;
}

- (BOOL)sharing { return NO; }
- (void)viewDidLoad {
    [super viewDidLoad];
    self.view.backgroundColor = UIColor.systemBackgroundColor;
    _sessions = [NSMutableDictionary dictionary];
    _worker = [NSOperationQueue new];
    _worker.maxConcurrentOperationCount = 1;
    _worker.qualityOfService = NSQualityOfServiceUserInitiated;
    WKWebViewConfiguration *config = [WKWebViewConfiguration new];
    WKContentWorld *world = WKContentWorld.defaultClientWorld;
    JMDMessages *messages = [JMDMessages new];
    messages.receiver = self;
    [config.userContentController addScriptMessageHandlerWithReply:messages contentWorld:world name:@"justmd"];
    NSURL *bundle = [NSBundle.mainBundle.resourceURL URLByAppendingPathComponent:@"Reader"];
    _shell = [bundle URLByAppendingPathComponent:@"reader.html"];
    NSString *script = [NSString stringWithContentsOfURL:[bundle URLByAppendingPathComponent:@"reader.js"]
                                                encoding:NSUTF8StringEncoding error:NULL];
    if (self.sharing) {
        config.websiteDataStore = WKWebsiteDataStore.nonPersistentDataStore;
        script = [@"window.justmdShared = true;\n" stringByAppendingString:script ?: @""];
    }
    [config.userContentController addUserScript:[[WKUserScript alloc] initWithSource:script
        injectionTime:WKUserScriptInjectionTimeAtDocumentEnd forMainFrameOnly:YES inContentWorld:world]];
    _reader = [[WKWebView alloc] initWithFrame:CGRectZero configuration:config];
    _reader.navigationDelegate = self;
    _reader.allowsLinkPreview = NO;
    _reader.scrollView.contentInsetAdjustmentBehavior = UIScrollViewContentInsetAdjustmentNever;
    _reader.translatesAutoresizingMaskIntoConstraints = NO;
    [self.view addSubview:_reader];
    NSLayoutYAxisAnchor *top = self.view.topAnchor;
    if (self.sharing) {
        UIButton *done = [UIButton buttonWithType:UIButtonTypeSystem];
        done.translatesAutoresizingMaskIntoConstraints = NO;
        [done setTitle:@"完成" forState:UIControlStateNormal];
        [done addTarget:self action:@selector(finish:) forControlEvents:UIControlEventTouchUpInside];
        [self.view addSubview:done];
        [NSLayoutConstraint activateConstraints:@[
            [done.topAnchor constraintEqualToAnchor:self.view.safeAreaLayoutGuide.topAnchor],
            [done.trailingAnchor constraintEqualToAnchor:self.view.safeAreaLayoutGuide.trailingAnchor constant:-12],
            [done.widthAnchor constraintGreaterThanOrEqualToConstant:52],
            [done.heightAnchor constraintGreaterThanOrEqualToConstant:44]
        ]];
        top = done.bottomAnchor;
    }
    [NSLayoutConstraint activateConstraints:@[
        [_reader.topAnchor constraintEqualToAnchor:top],
        [_reader.bottomAnchor constraintEqualToAnchor:self.view.bottomAnchor],
        [_reader.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor],
        [_reader.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor]
    ]];
    [_reader loadFileURL:_shell allowingReadAccessToURL:bundle];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(updateFont:)
        name:UIContentSizeCategoryDidChangeNotification object:nil];
}

- (void)script:(NSString *)source {
    [_reader evaluateJavaScript:source inFrame:nil inContentWorld:WKContentWorld.defaultClientWorld
              completionHandler:nil];
}
- (void)updateFont:(NSNotification *)notification {
    CGFloat scale = [UIFont preferredFontForTextStyle:UIFontTextStyleBody].pointSize/17.0;
    [self script:[NSString stringWithFormat:@"document.documentElement.style.setProperty('--text-scale','%.4f')",scale]];
}
- (void)webView:(WKWebView *)webView didFinishNavigation:(WKNavigation *)navigation {
    [self updateFont:nil];
}
- (void)webView:(WKWebView *)view decidePolicyForNavigationAction:(WKNavigationAction *)action
    decisionHandler:(void (^)(WKNavigationActionPolicy))decisionHandler {
    BOOL local = action.targetFrame.isMainFrame && [action.request.URL isEqual:_shell];
    decisionHandler(local ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}
- (void)webViewWebContentProcessDidTerminate:(WKWebView *)webView {
    _request++;
    [_sessions removeAllObjects];
    _received = nil;
    _failure = self.sharing ? @"阅读页面已重新载入，请从来源应用再次分享。" : @"阅读页面已重新载入，请重新选择文件继续阅读。";
    [_reader loadFileURL:_shell allowingReadAccessToURL:_shell.URLByDeletingLastPathComponent];
}

- (void)publish:(JMDSnapshot *)snapshot request:(NSUInteger)request reply:(JMDReply)reply {
    JMDPart *identifier = [JMDPart new];
    jmd_ios_id(snapshot.document,(__bridge void *)identifier,receive);
    NSUInteger count = jmd_ios_count(snapshot.document);
    NSString *first = [snapshot chunk:0];
    dispatch_async(dispatch_get_main_queue(), ^{
        if (request != self->_request || self->_finished) { reply(nil,nil); return; }
        if (!first || !identifier.text) { reply(nil,@"无法读取附件正文。"); return; }
        if (++self->_ticket == 0) ++self->_ticket;
        NSNumber *session = count > 1 ? @(self->_ticket) : @0;
        if (count > 1) self->_sessions[session] = snapshot;
        BOOL text = [snapshot.name.pathExtension.lowercaseString isEqual:@"txt"];
        reply(@{@"id":identifier.text, @"name":snapshot.name, @"format":text ? @"text" : @"markdown",
                @"session":session, @"count":@(count), @"content":first},nil);
    });
}

// Coordinate the read with the file provider and close its security scope
// even when the document is too large, invalid or superseded by another URL.
- (void)open:(NSURL *)url reply:(JMDReply)reply {
    if (!url.isFileURL) { reply(nil,@"请选择本地附件。"); return; }
    NSUInteger request = ++_request;
    BOOL granted = [url startAccessingSecurityScopedResource];
    [_worker addOperationWithBlock:^{
        @autoreleasepool {
            JMDSnapshot *snapshot = [JMDSnapshot new];
            snapshot.name = url.lastPathComponent;
            JMDPart *error = [JMDPart new];
            NSError *coordination = nil;
            @try {
                NSFileCoordinator *files = [[NSFileCoordinator alloc] initWithFilePresenter:nil];
                [files coordinateReadingItemAtURL:url options:NSFileCoordinatorReadingWithoutChanges
                    error:&coordination byAccessor:^(NSURL *readable) {
                        snapshot.document = jmd_ios_open(readable.fileSystemRepresentation,
                            snapshot.name.UTF8String,(__bridge void *)error,receive);
                    }];
            } @finally {
                if (granted) [url stopAccessingSecurityScopedResource];
            }
            if (coordination || !snapshot.document) {
                dispatch_async(dispatch_get_main_queue(), ^{
                    reply(nil,request == self->_request ?
                        (error.text ?: @"无法读取附件，授权可能已失效。请重新选择文件。") : nil);
                });
                return;
            }
            [self publish:snapshot request:request reply:reply];
        }
    }];
}

- (void)deliver:(NSDictionary *)attachment error:(NSString *)error {
    if (_finished || (!attachment && !error)) return;
    if (_received) [_sessions removeObjectForKey:_received[@"session"]];
    _received = attachment;
    _failure = error;
    [self script:@"window.dispatchEvent(new Event('attachment-opened'))"];
}
- (BOOL)openURL:(NSURL *)url {
    if (!url.isFileURL) return NO;
    [self loadViewIfNeeded];
    [self open:url reply:^(id attachment,NSString *error) {
        [self deliver:attachment error:error];
    }];
    return YES;
}

// File representations expire at the end of the provider callback. Take
// the immutable snapshot synchronously while the grant is valid. Do not
// retain the URL, move the source or stage data in a shared container.
- (void)receiveProvider:(NSItemProvider *)provider {
    NSString *type = nil;
    for (NSString *identifier in provider.registeredTypeIdentifiers) {
        if ([identifier isEqual:@"net.daringfireball.markdown"] ||
            [[UTType typeWithIdentifier:identifier] conformsToType:UTTypePlainText]) {
            type = identifier;
            break;
        }
    }
    if (!type && [provider hasItemConformingToTypeIdentifier:UTTypeFileURL.identifier])
        type = UTTypeFileURL.identifier;
    if (!type) { [self deliver:nil error:@"请分享一个 Markdown 或 TXT 文件。"]; return; }
    NSString *suggested = provider.suggestedName.lastPathComponent;
    NSUInteger request = ++_request;
    __weak JMDReaderController *weak = self;
    void (^read)(NSURL *) = ^(NSURL *url) {
        @autoreleasepool {
            JMDReaderController *owner = weak;
            if (!owner) return;
            JMDPart *failure = [JMDPart new];
            JMDSnapshot *snapshot = [JMDSnapshot new];
            snapshot.name = suggested.pathExtension.length ? suggested : url.lastPathComponent;
            if (url.isFileURL) {
                BOOL granted = [url startAccessingSecurityScopedResource];
                @try {
                    snapshot.document = jmd_ios_open(url.fileSystemRepresentation,snapshot.name.UTF8String,
                        (__bridge void *)failure,receive);
                } @finally {
                    if (granted) [url stopAccessingSecurityScopedResource];
                }
            }
            if (!snapshot.document) {
                dispatch_async(dispatch_get_main_queue(),^{
                    if (owner->_request == request)
                        [owner deliver:nil error:failure.text ?: @"无法读取共享文件，请从来源应用再次分享。"];
                });
                return;
            }
            [owner publish:snapshot request:request reply:^(id value,NSString *error) {
                [weak deliver:value error:error];
            }];
        }
    };
    if ([type isEqual:UTTypeFileURL.identifier]) {
        _provider = [provider loadDataRepresentationForTypeIdentifier:type
            completionHandler:^(NSData *data, NSError *error) {
                read(!error && data.length ? [NSURL URLWithDataRepresentation:data relativeToURL:nil] : nil);
            }];
    } else {
        _provider = [provider loadFileRepresentationForTypeIdentifier:type completionHandler:^(NSURL *url,NSError *error) {
            read(error ? nil : url);
        }];
    }
}

- (void)finish:(id)sender {
    if (!self.sharing || _finished) return;
    _finished = YES;
    _request++;
    [_provider cancel];
    _provider = nil;
    [_sessions removeAllObjects];
    _received = nil;
    // Give the reader a chance to flush the position only. A terminated
    // web process must not keep the user in the share sheet.
    __block BOOL returned = NO;
    void (^done)(void) = ^{
        if (returned) return;
        returned = YES;
        [self.extensionContext completeRequestReturningItems:@[] completionHandler:nil];
    };
    [_reader evaluateJavaScript:@"window.dispatchEvent(new Event('pagehide'))" inFrame:nil
        inContentWorld:WKContentWorld.defaultClientWorld completionHandler:^(id result,NSError *error) { done(); }];
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,250*NSEC_PER_MSEC),dispatch_get_main_queue(),done);
}
- (void)documentPicker:(UIDocumentPickerViewController *)controller didPickDocumentsAtURLs:(NSArray<NSURL *> *)urls {
    JMDReply reply = _picker;
    _picker = nil;
    if (reply) [self open:urls.firstObject reply:reply];
}
- (void)documentPickerWasCancelled:(UIDocumentPickerViewController *)controller {
    JMDReply reply = _picker;
    _picker = nil;
    if (reply) reply(nil,nil);
}

// Store only bounded position metadata. Never persist the attachment contents
// or a URL bookmark; authorization belongs to each open request.
- (BOOL)savePosition:(NSDictionary *)args {
    NSString *key = args[@"key"];
    NSDictionary *value = args[@"position"];
    if (![key isKindOfClass:NSString.class] || !key.length || key.length > 1024 ||
        ![value isKindOfClass:NSDictionary.class]) return NO;
    for (NSString *field in @[@"block",@"fraction",@"ratio"]) {
        if (![value[field] isKindOfClass:NSNumber.class] || !isfinite([value[field] doubleValue])) return NO;
    }
    NSUserDefaults *defaults = NSUserDefaults.standardUserDefaults;
    NSMutableArray *saved = [[defaults arrayForKey:@"reading.v1"] mutableCopy] ?: [NSMutableArray array];
    for (NSArray *entry in saved.copy) if ([entry.firstObject isEqual:key]) [saved removeObject:entry];
    [saved addObject:@[key,@{@"block":value[@"block"],@"fraction":value[@"fraction"],@"ratio":value[@"ratio"]}]];
    if (saved.count>250) [saved removeObjectsInRange:NSMakeRange(0,saved.count-250)];
    [defaults setObject:saved forKey:@"reading.v1"];
    return YES;
}
- (void)userContentController:(WKUserContentController *)controller didReceiveScriptMessage:(WKScriptMessage *)message
                 replyHandler:(JMDReply)reply {
    if (!message.frameInfo.isMainFrame || ![message.body isKindOfClass:NSDictionary.class]) {
        reply(nil,@"无效的阅读请求。");
        return;
    }
    NSString *command = message.body[@"command"];
    NSDictionary *args = message.body[@"args"];
    if (![args isKindOfClass:NSDictionary.class]) { reply(nil,@"无效参数。"); return; }
    if ([command isEqual:@"reading_positions"]) {
        reply([NSUserDefaults.standardUserDefaults arrayForKey:@"reading.v1"] ?: @[],nil);
    } else if ([command isEqual:@"store_reading_position"]) {
        reply(nil,[self savePosition:args] ? nil : @"阅读位置无效。");
    } else if ([command isEqual:@"receive_attachment"]) {
        reply(_received,_failure);
        _received = nil;
        _failure = nil;
    } else if ([command isEqual:@"pick_attachment"]) {
        if (self.sharing || _picker || self.presentedViewController) {
            reply(nil,@"请先完成当前选择。");
            return;
        }
        _picker = reply.copy;
        UTType *md = [UTType typeWithIdentifier:@"net.daringfireball.markdown"] ?: UTTypePlainText;
        UIDocumentPickerViewController *picker = [[UIDocumentPickerViewController alloc]
            initForOpeningContentTypes:@[md,UTTypePlainText] asCopy:NO];
        picker.delegate = self;
        [self presentViewController:picker animated:YES completion:nil];
    } else if ([command isEqual:@"attachment_chunk"]) {
        if (![args[@"session"] isKindOfClass:NSNumber.class]) { reply(nil,@"无效的阅读会话。"); return; }
        JMDSnapshot *snapshot = _sessions[args[@"session"]];
        NSNumber *index = args[@"index"];
        if (!snapshot || ![index isKindOfClass:NSNumber.class] || index.unsignedIntegerValue >= jmd_ios_count(snapshot.document)) {
            reply(nil,@"阅读会话已结束，请重新选择附件。");
            return;
        }
        [_worker addOperationWithBlock:^{
            NSString *part = [snapshot chunk:index.unsignedIntegerValue];
            dispatch_async(dispatch_get_main_queue(), ^{ reply(part,part ? nil : @"无法读取当前段落。"); });
        }];
    } else if ([command isEqual:@"release_attachment"]) {
        if ([args[@"session"] isKindOfClass:NSNumber.class]) [_sessions removeObjectForKey:args[@"session"]];
        reply(nil,nil);
    } else reply(nil,@"未知的阅读操作。");
}
@end
