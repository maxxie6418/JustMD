#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

// Opaque Rust objects. All views copy the callback input before returning.
typedef struct JMDState JMDState;
typedef struct JMDLoad JMDLoad;
typedef void (*TextCallback)(void *, const uint8_t *, size_t);
JMDState *jmd_create(void);
void jmd_destroy(JMDState *);
uint64_t jmd_begin(JMDState *);
bool jmd_fail(JMDState *, uint64_t);
// May run off the main thread. No window or Reader is borrowed.
JMDLoad *jmd_load(const char *, bool obsidian, void *,
    void (*)(void *, const uint8_t *, size_t, uint32_t),
    void (*)(void *, const uint8_t *, size_t, uint8_t, size_t, size_t), TextCallback);
// Consumes the non-null load even if its window has gone away.
bool jmd_accept(JMDState *, uint64_t, JMDLoad *, size_t);
size_t jmd_resume(const JMDState *);
uint64_t jmd_position_key(const char *);
size_t jmd_map(const JMDState *, size_t, bool, bool);
void jmd_source(const JMDState *, void *, TextCallback);
void jmd_close(JMDState *);

typedef struct {
    uint32_t background, foreground, secondary, accent, chrome, separator, desk;
} JMDPalette;
JMDPalette jmd_palette(size_t index, bool system_dark);
void jmd_theme_names(void *, TextCallback);
void jmd_status(const JMDState *, size_t *characters, size_t *minutes, void *, TextCallback);
void jmd_restyle(const JMDState *, void *, void (*)(void *, size_t, size_t, uint32_t));

// Strings are borrowed until the callback returns. Locations count UTF-16 units.
typedef struct { const uint8_t *data; size_t length; } JMDBytes;
// Ordered, non-overlapping style runs in the original, editable source.
// Hide only JMD_MARKER runs outside the active paragraph. No text is replaced.
// Task [x]/[ ] and unordered list tokens are visible, independently
// addressable runs. They never carry JMD_MARKER.
enum { JMD_MARKER = 1024, JMD_TASK_MARKER = 1 << 16, JMD_BULLET_MARKER = 1 << 17 };
enum { JMD_PREVIEW_HIGHLIGHT = 1 << 11 };
void jmd_instant(JMDBytes source, void *context,
    void (*span)(void *, size_t start, size_t length, uint32_t flags));
// AppKit keeps its source text verbatim (no leading BOM in these strings).
// The preview carries the caller's baseline revision. Consume it with jmd_accept.
bool jmd_bom(const JMDLoad *);
JMDLoad *jmd_edited(const char *path, JMDBytes edited, bool bom,
    uint64_t revision, bool obsidian, void *context,
    void (*)(void *, const uint8_t *, size_t, uint32_t),
    void (*)(void *, const uint8_t *, size_t, uint8_t, size_t, size_t), TextCallback error);
// Returns the written revision. Zero without an error callback means a conflict.
// A non-null copy destination is create-only and leaves the source untouched.
uint64_t jmd_save_source(const char *path, JMDBytes edited, bool bom,
    uint64_t expected, const char *copy_or_null, void *context, TextCallback error);
// Owned recovery lease. New records use a null id, unnamed drafts a null
// path, empty original and zero revision. Release never discards a snapshot.
typedef struct JMDRecovery JMDRecovery;
// Elapsed times in ms. Returns UINT64_MAX when disabled, 0 when due.
uint64_t jmd_autosave_delay(uint8_t mode, uint64_t first_ms, uint64_t last_ms);
JMDRecovery *jmd_recovery_claim(const char *directory, const char *id_or_null, void *, TextCallback error);
void jmd_recovery_release(JMDRecovery *);
bool jmd_recovery_put(const JMDRecovery *, const char *path_or_null, JMDBytes original,
    JMDBytes edited, bool bom, uint64_t revision, void *, TextCallback error);
bool jmd_recovery_clear(const JMDRecovery *, void *, TextCallback error);
bool jmd_recovery_list(const char *directory, void *,
    void (*entry)(void *, JMDBytes id, JMDBytes path), TextCallback error);
bool jmd_recovery_read(const JMDRecovery *, void *,
    void (*data)(void *, JMDBytes path, JMDBytes original, JMDBytes edited, bool bom,
        uint64_t revision), TextCallback error);
// Read before jmd_accept consumes the snapshot. Tags (kind 1) are newline-separated.
uint64_t jmd_metadata(const JMDLoad *, void *, void (*)(void *, JMDBytes, JMDBytes, uint8_t));
// Worker-safe. A zero revision signals an error. Pass the original Markdown to compare.
uint64_t jmd_file_revision(const char *, void *, TextCallback error);
uint64_t jmd_compare_file(const char *, JMDBytes current, bool source, void *,
                          TextCallback left, TextCallback right, TextCallback error);
typedef struct { size_t start, length; } JMDSpan;
typedef struct JMDInstantSnapshot JMDInstantSnapshot;
JMDInstantSnapshot *jmd_instant_update(const JMDInstantSnapshot *previous, JMDBytes source, JMDSpan lines,
        JMDSpan *actual, void *, void (*span)(void *, size_t start, size_t length, uint32_t flags));
void jmd_instant_release(JMDInstantSnapshot *);
// The callback copies one replacement and the final selection synchronously.
// An inapplicable command (for example Return outside a list) emits nothing.
typedef void (*JMDEditCallback)(void *, JMDSpan, JMDBytes, JMDSpan);
void jmd_format(JMDBytes source, JMDSpan selection, uint8_t command, void *, JMDEditCallback);
uint32_t jmd_inline_state(JMDBytes lines, JMDSpan selection);
void jmd_insert_image(JMDBytes source, JMDSpan selection, const char *doc_or_null,
                      const char *image, void *, JMDEditCallback);
typedef struct JMDStagedImage JMDStagedImage;
JMDStagedImage *jmd_stage_image(const char *document, JMDBytes data, JMDBytes ext, void *, TextCallback path);
void jmd_finish_image(JMDStagedImage *, bool inserted);
void jmd_table_edit(JMDBytes source, size_t at, uint8_t action, JMDBytes argument, void *, JMDEditCallback);
typedef struct {
    JMDSpan range, field, rowRange;
    size_t table, row, column, rows, columns;
} JMDCellTarget;
void jmd_table_cell(JMDBytes source, size_t at, void *, void (*)(void *, JMDCellTarget, JMDBytes));
void jmd_table_column(JMDBytes source, size_t at, void *, void (*)(void *, uint8_t, uint16_t, JMDBytes));
void jmd_table_copy(JMDBytes source, JMDSpan selection, void *, TextCallback);
void jmd_set_property(JMDBytes source, JMDBytes key, JMDBytes value, void *, JMDEditCallback);
bool jmd_export_html(const char *path, JMDBytes source, const char *target, void *, TextCallback error);
// Same layout as Rust Draw. A line stores its endpoint in w and h.
typedef struct {
    float x, y, w, h, weight;
    uint8_t op, variant, ink, fill;
    JMDBytes label;
} JMDDraw;
typedef struct {
    void (*cell)(void *, size_t columns, size_t index, JMDSpan, uint8_t alignment, uint8_t kind, uint16_t width);
    void (*code)(void *, JMDSpan, JMDBytes language, JMDBytes source);
    void (*link)(void *, JMDSpan, JMDBytes target, JMDBytes title);
    void (*image)(void *, JMDSpan, JMDBytes target, JMDBytes title, JMDBytes alt);
    void (*figure)(void *, JMDSpan, uint8_t kind, JMDBytes source, float w, float h, float baseline,
                   const JMDDraw *items, size_t count);
} JMDCallbacks;
void jmd_elements(const JMDLoad *, void *, const JMDCallbacks *, TextCallback root);
bool jmd_image_data(JMDBytes root, JMDBytes target, void *, TextCallback);
typedef void (*JMDLinkCallback)(void *, uint8_t kind, size_t heading, JMDBytes value);
void jmd_resolve_link(const JMDState *, size_t index, void *, JMDLinkCallback);
