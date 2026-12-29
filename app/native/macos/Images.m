#import "Reader.h"
#import "Core.h"
#import "Recovery.h"
#import <ImageIO/ImageIO.h>

static const NSUInteger maxFile = 20*1024*1024, maxBitmap = 96*1024*1024;

// A file promised by a pasteboard can change size while being read.
static NSData *readImage(NSURL *url) {
    NSNumber *regular;
    if (![url getResourceValue:&regular forKey:NSURLIsRegularFileKey error:NULL] || !regular.boolValue) return nil;
    NSFileHandle *input = [NSFileHandle fileHandleForReadingFromURL:url error:NULL];
    if (!input) return nil;
    NSMutableData *data = [NSMutableData data];
    @try {
        while (data.length<=maxFile) {
            NSError *error = nil;
            NSData *part = [input readDataUpToLength:MIN(256*1024,maxFile+1-data.length) error:&error];
            if (error) return nil;
            if (!part.length) return data;
            [data appendData:part];
        }
    } @finally {
        [input closeAndReturnError:NULL];
    }
    return nil;
}

// Preserve bytes of supported source formats. The system often supplies
// screenshots as TIFF. Decode it within the bitmap budget and store PNG.
static NSData *decode(NSData *input, NSString **ext) {
    if (!input.length || input.length>maxBitmap) return nil;
    CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)input,NULL);
    if (!source) return nil;
    @try {
        NSString *type = (__bridge NSString *)CGImageSourceGetType(source);
        NSDictionary *formats = @{@"public.png":@"png",@"public.jpeg":@"jpg",@"com.compuserve.gif":@"gif",
            @"public.webp":@"webp",@"org.webmproject.webp":@"webp",@"com.microsoft.bmp":@"bmp",@"public.avif":@"avif"};
        BOOL convert = [type isEqual:@"public.tiff"];
        if (!type || !CGImageSourceGetCount(source) ||
            (!convert && (input.length>maxFile || !formats[type]))) return nil;
        NSDictionary *meta = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source,0,NULL));
        double w = [meta[(__bridge NSString *)kCGImagePropertyPixelWidth] doubleValue];
        double h = [meta[(__bridge NSString *)kCGImagePropertyPixelHeight] doubleValue];
        if (!(w>0 && h>0 && w*h<=maxBitmap/4)) return nil;
        NSDictionary *options = @{(__bridge NSString *)kCGImageSourceShouldCacheImmediately:@YES};
        CGImageRef image = CGImageSourceCreateImageAtIndex(source,0,(__bridge CFDictionaryRef)options);
        if (!image) return nil;
        @try {
            if (!CGImageGetHeight(image) || CGImageGetBytesPerRow(image)>maxBitmap/CGImageGetHeight(image) ||
                CGImageSourceGetStatusAtIndex(source,0)!=kCGImageStatusComplete) return nil;
            if (!convert) { *ext = formats[type]; return input; }
            *ext = @"png";
            NSMutableData *data = [NSMutableData data];
            CGImageDestinationRef output = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)data,
                CFSTR("public.png"),1,NULL);
            if (!output) return nil;
            CGImageDestinationAddImage(output,image,NULL);
            BOOL complete = CGImageDestinationFinalize(output);
            CFRelease(output);
            return complete && data.length<=maxFile ? data : nil;
        } @finally {
            CGImageRelease(image);
        }
    } @finally {
        CFRelease(source);
    }
}

static void receivePath(void *context, const uint8_t *bytes, size_t length) {
    [(__bridge NSMutableString *)context appendString:JMDString(bytes,length)];
}

@implementation JMDReader (Images)
- (void)importImage:(NSURL *)url bitmap:(NSData *)bitmap current:(BOOL (^)(void))current {
    if (!current()) return;
    NSURL *document = self.window.representedURL;
    __weak JMDReader *weak = self;
    [self.loads addOperationWithBlock:^{
        @autoreleasepool {
            NSString *ext = nil;
            NSData *image = decode(bitmap ?: readImage(url),&ext);
            NSData *suffix = [ext dataUsingEncoding:NSUTF8StringEncoding];
            NSMutableString *path = [NSMutableString string];
            JMDStagedImage *asset = image ? jmd_stage_image(document.fileSystemRepresentation,
                (JMDBytes){image.bytes,image.length},(JMDBytes){suffix.bytes,suffix.length},
                (__bridge void *)path,receivePath) : NULL;
            dispatch_async(dispatch_get_main_queue(),^{
                JMDReader *owner = weak;
                BOOL inserted = NO;
                @try {
                    if (!owner || !current() || ![owner.window.representedURL isEqual:document]) return;
                    if (!asset || !path.length) {
                        [owner editingError:image ? @"无法在文档目录中写入图片。请检查文件夹权限和可用空间。"
                            : @"图片不可读、格式不受支持或过大。图片文件上限为 20 MiB，解码上限为 96 MiB。"];
                        return;
                    }
                    [owner.window makeFirstResponder:owner.text];
                    inserted = [owner.text insertImageURL:[NSURL fileURLWithPath:path]];
                    if (!inserted) [owner editingError:@"无法在当前位置插入图片。"];
                } @finally {
                    // An undo may be redone later. Keep the image once a
                    // reference exists. Drop only our unpublished file.
                    jmd_finish_image(asset,inserted);
                }
            });
        }
    }];
}
- (void)insertSavedImage:(NSURL *)url bitmap:(NSData *)bitmap current:(BOOL (^)(void))current {
    if (!current()) return;
    if (!url) { [self importImage:nil bitmap:bitmap current:current]; return; }
    if ([self.text insertImageURL:url]) return;
    NSAlert *alert = [NSAlert new];
    alert.messageText = @"将图片复制到文档所在文件夹？";
    alert.informativeText = @"无法直接使用这张图片的相对路径。将创建一个新文件，保留原图。";
    [alert addButtonWithTitle:@"复制并插入"];
    [alert addButtonWithTitle:@"取消"].keyEquivalent = @"\e";
    [alert beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse response) {
        if (response == NSAlertFirstButtonReturn) [self importImage:url bitmap:nil current:current];
    }];
}
@end
