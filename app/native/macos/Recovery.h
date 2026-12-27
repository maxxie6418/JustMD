#import <Cocoa/Cocoa.h>
#import "Core.h"

NSString *JMDString(const uint8_t *bytes, size_t length);

// All disk access and ownership changes run on one serial worker. Holding
// a lease prevents another window or process from offering a live draft.
@interface JMDCheckpoint : NSObject
+ (void)setDirectoryForTesting:(NSURL *)directory;
+ (void)flush;
- (void)writeURL:(NSURL *)url original:(NSString *)original text:(NSString *)text
             bom:(BOOL)bom revision:(uint64_t)revision completion:(void (^)(NSString *error))done;
- (void)clear:(void (^)(NSString *error))done;
@end

@interface JMDRecoveryEntry : NSObject
@property(nonatomic, readonly) NSString *identifier;
@property(nonatomic, readonly) NSURL *url;
@property(nonatomic, readonly) NSString *original, *edited;
@property(nonatomic, readonly) BOOL bom;
@property(nonatomic, readonly) uint64_t revision;
+ (void)list:(void (^)(NSArray<JMDRecoveryEntry *> *entries, NSString *error))done;
- (void)claim:(void (^)(JMDCheckpoint *lease, NSString *error))done;
+ (void)choose:(NSArray<JMDRecoveryEntry *> *)entries inWindow:(NSWindow *)window
    completion:(void (^)(JMDRecoveryEntry *entry, BOOL discard))done;
@end
