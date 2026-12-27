#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// Call on the main thread. append copies the borrowed UTF-8 slice synchronously.
// The worker callback must dispatch back to the main thread and check generation.
typedef void (*mac_append_fn)(void *, const uint8_t *, size_t, uint32_t);
// 0 = error, 1 = full document (C2 or fallback), 2 = C3 prefix and pending index.
uint32_t mac_start(const char *path, bool c3, void *ctx, mac_append_fn append,
                   uint64_t generation, void (*ready)(uint64_t));
size_t mac_prefix_count(void); // C3 prefix block count, available immediately.
size_t mac_accept(void);       // After ready, returns total C3 block count.
// Zero-based, clipped at the end. Synchronously emits only the requested blocks.
void mac_range(size_t first, size_t count, void *ctx, mac_append_fn append);

#ifdef __cplusplus
}
#endif
