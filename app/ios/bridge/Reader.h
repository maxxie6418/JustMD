#pragma once
#include <stddef.h>
#include <stdint.h>

// The caller holds the security-scoped URL only during open. Bytes passed
// to callbacks are borrowed and must be copied before returning to Rust.
typedef struct JMDAttachment JMDAttachment;
typedef void (*JMDText)(void *, const uint8_t *, size_t);
JMDAttachment *jmd_ios_open(const char *file, const char *name, void *, JMDText error);
size_t jmd_ios_count(const JMDAttachment *);
void jmd_ios_id(const JMDAttachment *, void *, JMDText);
void jmd_ios_chunk(const JMDAttachment *, size_t index, void *, JMDText);
void jmd_ios_release(JMDAttachment *);
