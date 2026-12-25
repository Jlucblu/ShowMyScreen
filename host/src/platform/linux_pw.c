// Screen capture straight from PipeWire (the GStreamer source drops what we need): frames plus the
// cursor as metadata (its real image, also when only the cursor moves or the laptop's own mouse
// moves it), the cursor blended in here, and at most one frame per frame time handed to the host.
#include <pthread.h>
#include <pipewire/pipewire.h>
#include <spa/param/video/format-utils.h>
#include <spa/buffer/meta.h>
#include <spa/utils/result.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include "linux_gl.h"

struct ipd_pw;
typedef void (*ipd_emit_fn)(void *ctx, struct ipd_pw *pw, int w, int h);

#define CURSOR_META_SIZE(w, h) \
    ((int)(sizeof(struct spa_meta_cursor) + sizeof(struct spa_meta_bitmap) + (w) * (h) * 4))

// When pictures go: at most one per interval, none held longer than needed.
struct ipd_pace {
    uint64_t next;    // the time of the next one, 0 at first
    uint64_t came;    // the last change on the screen
    uint64_t shifted; // when the schedule last moved to the changes
    uint32_t waiting; // changes since the last one sent
};

// A change at now: how long it has to wait (0: send it now). Up to a quarter of the interval early counts as on time: the
// screen's own timing wobbles.
uint64_t ipd_pace_came(struct ipd_pace *p, uint64_t now, uint64_t interval) {
    p->came = now;
    p->waiting++;
    return now + interval / 4 < p->next ? p->next - now : 0;
}

// One was sent. The next is due an interval after this one was due, not after it went: timers fire late, and that summed up
// until a picture was overwritten by the one after it (56-59 of 60 a second went out, 2026-12-25). When the only change since
// the last one had to wait, the screen is no faster than we are, only the schedule lies badly: it moves to the
// changes, once a second at most (a 75 Hz screen looks the same).
void ipd_pace_sent(struct ipd_pace *p, uint64_t now, uint64_t interval) {
    if (p->waiting == 1 && p->came + interval / 4 < p->next && now - p->shifted >= 1000000000ull) {
        p->next = p->came + interval;
        p->shifted = now;
    } else {
        p->next = (now > p->next + interval ? now : p->next) + interval;
    }
    p->waiting = 0;
}

struct ipd_pw {
    struct pw_thread_loop *loop;
    struct pw_context *context;
    struct pw_core *core;
    struct spa_hook core_listener;
    struct pw_stream *stream;
    struct spa_hook stream_listener;
    struct spa_source *timer;
    ipd_emit_fn emit;
    void *ctx;
    uint64_t interval_ns, idle_ns;
    int want_w, want_h, fps;

    int w, h;          // negotiated size
    int dmabuf, bad_reads, bad_buffers;
    uint32_t fourcc;
    uint64_t modifier;
    uint8_t *frame;    // last frame, BGRx, stride w*4
    int have_frame;

    int cur_visible, cur_seen, cx, cy, hx, hy, cw, ch;
    uint8_t *cbits; // cursor image, premultiplied BGRA, stride cw*4
    size_t cbits_cap;

    int dirty;
    struct ipd_pace pace;
    uint64_t last_emit;
    _Atomic int failed; // written by the PipeWire thread, read by the one that pulls the video
    int state;
    char err[256];
};

static int debug(void) {
    static int d = -1;
    if (d < 0) d = getenv("IPD_PW_DEBUG") != NULL;
    return d;
}

static uint64_t now_ns(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint64_t)t.tv_sec * 1000000000ull + t.tv_nsec;
}

static void arm(struct ipd_pw *p, uint64_t in_ns) {
    struct timespec v = { .tv_sec = in_ns / 1000000000ull, .tv_nsec = in_ns % 1000000000ull };
    if (v.tv_sec == 0 && v.tv_nsec == 0) v.tv_nsec = 1;
    pw_loop_update_timer(pw_thread_loop_get_loop(p->loop), p->timer, &v, NULL, false);
}

static void emit_now(struct ipd_pw *p, uint64_t now) {
    if (debug()) fprintf(stderr, "pw: emit have=%d cur=%d %d,%d %dx%d\n", p->have_frame, p->cur_visible, p->cx, p->cy, p->cw, p->ch);
    p->dirty = 0;
    p->last_emit = now;
    ipd_pace_sent(&p->pace, now, p->interval_ns);
    if (p->have_frame && p->emit) p->emit(p->ctx, p, p->w, p->h);
    arm(p, p->idle_ns); // a still screen is re-sent now and then (a requested keyframe needs a frame)
}

// something changed: send it now, or when the frame time since the last one is up
static void schedule(struct ipd_pw *p) {
    p->dirty = 1;
    uint64_t now = now_ns(), wait = ipd_pace_came(&p->pace, now, p->interval_ns);
    if (wait) arm(p, wait);
    else emit_now(p, now);
}

static void on_timer(void *data, uint64_t expirations) {
    (void)expirations;
    struct ipd_pw *p = data;
    if (debug()) fprintf(stderr, "pw: timer dirty=%d\n", p->dirty);
    uint64_t now = now_ns();
    if (p->dirty || now - p->last_emit >= p->idle_ns) emit_now(p, now);
    else arm(p, p->idle_ns - (now - p->last_emit));
}

static void fail(struct ipd_pw *p, const char *what) {
    if (!p->failed) snprintf(p->err, sizeof p->err, "%s", what);
    p->failed = 1;
    pw_thread_loop_signal(p->loop, false);
}

static void on_state_changed(void *data, enum pw_stream_state old, enum pw_stream_state state, const char *error) {
    (void)old;
    struct ipd_pw *p = data;
    if (debug()) fprintf(stderr, "pw: state %s -> %s %s\n", pw_stream_state_as_string(old), pw_stream_state_as_string(state), error ? error : "");
    p->state = state;
    if (state == PW_STREAM_STATE_ERROR) fail(p, error ? error : "stream error");
    else if (state == PW_STREAM_STATE_UNCONNECTED && old != PW_STREAM_STATE_UNCONNECTED) fail(p, "stream disconnected");
    pw_thread_loop_signal(p->loop, false);
}

static void on_param_changed(void *data, uint32_t id, const struct spa_pod *param) {
    struct ipd_pw *p = data;
    if (param == NULL || id != SPA_PARAM_Format) return;
    struct spa_video_info_raw info = {0};
    uint32_t mt, mst;
    if (spa_format_parse(param, &mt, &mst) < 0 || mt != SPA_MEDIA_TYPE_video || mst != SPA_MEDIA_SUBTYPE_raw) return;
    if (spa_format_video_raw_parse(param, &info) < 0) return;
    int w = info.size.width, h = info.size.height;
    if (debug()) fprintf(stderr, "pw: format %ux%u fmt %u\n", w, h, info.format);
    p->dmabuf = spa_pod_find_prop(param, NULL, SPA_FORMAT_VIDEO_modifier) != NULL;
    p->modifier = info.modifier;
    p->fourcc = info.format == SPA_VIDEO_FORMAT_BGRA ? IPD_FOURCC_AR24 : IPD_FOURCC_XR24;
    if (debug()) fprintf(stderr, "pw: dmabuf %d modifier %llx\n", p->dmabuf, (unsigned long long)p->modifier);
    if (w != p->w || h != p->h || !p->frame) {
        free(p->frame);
        p->frame = calloc((size_t)w * h, 4);
        p->w = w;
        p->h = h;
        p->have_frame = 0;
    }
    uint8_t buf[1024];
    struct spa_pod_builder b = SPA_POD_BUILDER_INIT(buf, sizeof buf);
    const struct spa_pod *params[3];
    params[0] = spa_pod_builder_add_object(&b, SPA_TYPE_OBJECT_ParamBuffers, SPA_PARAM_Buffers,
        SPA_PARAM_BUFFERS_buffers, SPA_POD_CHOICE_RANGE_Int(4, 2, 8),
        SPA_PARAM_BUFFERS_dataType, SPA_POD_CHOICE_FLAGS_Int(p->dmabuf ? 1 << SPA_DATA_DmaBuf : (1 << SPA_DATA_MemFd) | (1 << SPA_DATA_MemPtr)));
    params[1] = spa_pod_builder_add_object(&b, SPA_TYPE_OBJECT_ParamMeta, SPA_PARAM_Meta,
        SPA_PARAM_META_type, SPA_POD_Id(SPA_META_Header),
        SPA_PARAM_META_size, SPA_POD_Int(sizeof(struct spa_meta_header)));
    params[2] = spa_pod_builder_add_object(&b, SPA_TYPE_OBJECT_ParamMeta, SPA_PARAM_Meta,
        SPA_PARAM_META_type, SPA_POD_Id(SPA_META_Cursor),
        SPA_PARAM_META_size, SPA_POD_CHOICE_RANGE_Int(CURSOR_META_SIZE(256, 256), CURSOR_META_SIZE(1, 1), CURSOR_META_SIZE(512, 512)));
    pw_stream_update_params(p->stream, params, 3);
}

// h rows of row bytes, stride apart, from offset on lie within size bytes
int ipd_pw_fits(uint64_t offset, int64_t stride, int64_t h, uint64_t row, uint64_t size) {
    if (h <= 0 || stride < 0 || (uint64_t)stride < row || offset > size) return 0;
    return (uint64_t)stride * (uint64_t)(h - 1) + row <= size - offset; // (32-bit numbers all: no overflow)
}

static void bad_buffer(struct ipd_pw *p, const char *what) {
    if (p->bad_buffers++ == 0) fprintf(stderr, "capture: a %s past the end of its buffer, skipped\n", what);
}

// cursor image → premultiplied BGRA; room: the bytes from bm to the end of the metadata. 1: taken
static int take_bitmap(struct ipd_pw *p, const struct spa_meta_bitmap *bm, size_t room) {
    int w = bm->size.width, h = bm->size.height;
    if (w <= 0 || h <= 0 || w > 1024 || h > 1024) return 0;
    int stride = bm->stride ? bm->stride : w * 4;
    if (!ipd_pw_fits(bm->offset, stride, h, (uint64_t)w * 4, room)) {
        bad_buffer(p, "cursor image");
        return 0;
    }
    size_t need = (size_t)w * h * 4;
    if (need > p->cbits_cap) {
        uint8_t *n = realloc(p->cbits, need);
        if (!n) return 0;
        p->cbits = n;
        p->cbits_cap = need;
    }
    int ri, gi, bi, ai;
    switch (bm->format) {
    case SPA_VIDEO_FORMAT_RGBA: ri = 0; gi = 1; bi = 2; ai = 3; break;
    case SPA_VIDEO_FORMAT_BGRA: ri = 2; gi = 1; bi = 0; ai = 3; break;
    case SPA_VIDEO_FORMAT_ARGB: ri = 1; gi = 2; bi = 3; ai = 0; break;
    case SPA_VIDEO_FORMAT_ABGR: ri = 3; gi = 2; bi = 1; ai = 0; break;
    default: return 0;
    }
    const uint8_t *src = SPA_PTROFF(bm, bm->offset, const uint8_t);
    for (int y = 0; y < h; y++) {
        const uint8_t *s = src + (size_t)y * stride;
        uint8_t *d = p->cbits + (size_t)y * w * 4;
        for (int x = 0; x < w; x++, s += 4, d += 4) {
            d[0] = s[bi]; d[1] = s[gi]; d[2] = s[ri]; d[3] = s[ai];
        }
    }
    p->cw = w;
    p->ch = h;
    return 1;
}

static int read_cursor(struct ipd_pw *p, struct spa_buffer *buf) {
    struct spa_meta_cursor *mc = spa_buffer_find_meta_data(buf, SPA_META_Cursor, sizeof *mc);
    if (!mc) return 0;
    int changed = 0;
    if (!spa_meta_cursor_is_valid(mc)) {
        changed = p->cur_visible;
        p->cur_visible = 0;
        return changed;
    }
    const struct spa_meta *meta = spa_buffer_find_meta(buf, SPA_META_Cursor);
    if (mc->bitmap_offset >= sizeof *mc && !ipd_pw_fits(mc->bitmap_offset, sizeof(struct spa_meta_bitmap), 1, sizeof(struct spa_meta_bitmap), meta->size)) {
        bad_buffer(p, "cursor image");
    } else if (mc->bitmap_offset >= sizeof *mc) {
        const struct spa_meta_bitmap *bm = SPA_PTROFF(mc, mc->bitmap_offset, const struct spa_meta_bitmap);
        if (bm->format != 0 && bm->size.width > 0) changed = take_bitmap(p, bm, meta->size - mc->bitmap_offset);
    }
    if (!p->cur_visible || mc->position.x != p->cx || mc->position.y != p->cy || mc->hotspot.x != p->hx || mc->hotspot.y != p->hy)
        changed = 1;
    p->cur_visible = p->cur_seen = 1;
    p->cx = mc->position.x;
    p->cy = mc->position.y;
    p->hx = mc->hotspot.x;
    p->hy = mc->hotspot.y;
    return changed;
}

static int read_frame(struct ipd_pw *p, struct spa_buffer *buf) {
    struct spa_meta_header *hdr = spa_buffer_find_meta_data(buf, SPA_META_Header, sizeof *hdr);
    if (hdr && (hdr->flags & SPA_META_HEADER_FLAG_CORRUPTED)) return 0;
    if (buf->n_datas < 1 || !p->frame) return 0;
    struct spa_data *d = &buf->datas[0];
    if (d->type == SPA_DATA_DmaBuf) {
        if (!d->chunk || d->chunk->size == 0 || (d->chunk->flags & SPA_CHUNK_FLAG_CORRUPTED)) return 0; // cursor-only update
        if (!ipd_gl_read(d->fd, p->fourcc, p->modifier, d->chunk->offset, d->chunk->stride, p->w, p->h, p->frame)) {
            if (p->bad_reads++ == 0) fprintf(stderr, "capture: cannot read a DMA-BUF frame (modifier %llx)\n", (unsigned long long)p->modifier);
            return 0;
        }
        p->have_frame = 1;
        return 1;
    }
    if (!d->data || !d->chunk || d->chunk->size == 0 || (d->chunk->flags & SPA_CHUNK_FLAG_CORRUPTED)) return 0; // cursor-only update
    int stride = d->chunk->stride ? d->chunk->stride : p->w * 4;
    const uint8_t *src = SPA_PTROFF(d->data, d->chunk->offset, const uint8_t);
    size_t row = (size_t)p->w * 4;
    if (!ipd_pw_fits(d->chunk->offset, stride, p->h, row, d->maxsize)) {
        bad_buffer(p, "frame");
        return 0;
    }
    if (stride == (int)row) memcpy(p->frame, src, row * p->h);
    else
        for (int y = 0; y < p->h; y++) memcpy(p->frame + y * row, src + (size_t)y * stride, row);
    p->have_frame = 1;
    return 1;
}

static void on_process(void *data) {
    struct ipd_pw *p = data;
    struct pw_buffer *b;
    int changed = 0;
    int dbg = debug();
    while ((b = pw_stream_dequeue_buffer(p->stream))) {
        if (dbg) {
            struct spa_data *d = &b->buffer->datas[0];
            struct spa_meta_cursor *mc = spa_buffer_find_meta_data(b->buffer, SPA_META_Cursor, sizeof *mc);
            fprintf(stderr, "pw: buffer size %u metas %u cursor %p id %u pos %d,%d bmoff %u\n", d->chunk ? d->chunk->size : 0, b->buffer->n_metas, (void*)mc, mc ? mc->id : 0, mc ? mc->position.x : 0, mc ? mc->position.y : 0, mc ? mc->bitmap_offset : 0);
        }
        changed |= read_frame(p, b->buffer);
        changed |= read_cursor(p, b->buffer);
        pw_stream_queue_buffer(p->stream, b);
    }
    if (changed) {
        if (p->have_frame && p->state != PW_STREAM_STATE_STREAMING) p->state = PW_STREAM_STATE_STREAMING;
        pw_thread_loop_signal(p->loop, false);
        schedule(p);
    }
}

static const struct pw_stream_events stream_events = {
    PW_VERSION_STREAM_EVENTS,
    .state_changed = on_state_changed,
    .param_changed = on_param_changed,
    .process = on_process,
};

static void on_core_error(void *data, uint32_t id, int seq, int res, const char *message) {
    (void)seq;
    struct ipd_pw *p = data;
    if (id == PW_ID_CORE || res == -EPIPE) fail(p, message ? message : spa_strerror(res));
}

static const struct pw_core_events core_events = {
    PW_VERSION_CORE_EVENTS,
    .error = on_core_error,
};

// Copies the last frame to the middle of dst (dw x dh, BGRx, stride dst_stride; black around it) and draws
// the cursor on it. Called from the emit callback only (the PipeWire thread).
void ipd_pw_compose(struct ipd_pw *p, uint8_t *dst, int dst_stride, int dw, int dh) {
    size_t row = (size_t)p->w * 4;
    int left = (dw - p->w) / 2, top = (dh - p->h) / 2;
    if (left < 0 || top < 0) return;
    if (top > 0 || dh > p->h) {
        memset(dst, 0, (size_t)top * dst_stride);
        memset(dst + (size_t)(top + p->h) * dst_stride, 0, (size_t)(dh - top - p->h) * dst_stride);
    }
    if (dw > p->w)
        for (int y = top; y < top + p->h; y++) {
            memset(dst + (size_t)y * dst_stride, 0, (size_t)left * 4);
            memset(dst + (size_t)y * dst_stride + (size_t)(left + p->w) * 4, 0, (size_t)(dw - left - p->w) * 4);
        }
    dst += (size_t)top * dst_stride + (size_t)left * 4;
    if ((size_t)dst_stride == row) memcpy(dst, p->frame, row * p->h);
    else
        for (int y = 0; y < p->h; y++) memcpy(dst + (size_t)y * dst_stride, p->frame + y * row, row);
    if (!p->cur_visible || !p->cbits || p->cw == 0) return;
    int ox = p->cx - p->hx, oy = p->cy - p->hy;
    for (int y = 0; y < p->ch; y++) {
        int ty = oy + y;
        if (ty < 0 || ty >= p->h) continue;
        const uint8_t *s = p->cbits + (size_t)y * p->cw * 4;
        uint8_t *d = dst + (size_t)ty * dst_stride;
        for (int x = 0; x < p->cw; x++, s += 4) {
            int tx = ox + x;
            if (tx < 0 || tx >= p->w || s[3] == 0) continue;
            uint8_t *q = d + tx * 4;
            unsigned ia = 255 - s[3];
            q[0] = (uint8_t)(s[0] + (q[0] * ia + 127) / 255);
            q[1] = (uint8_t)(s[1] + (q[1] * ia + 127) / 255);
            q[2] = (uint8_t)(s[2] + (q[2] * ia + 127) / 255);
        }
    }
}

// The last cursor image, kept from one connection to the next: Mutter sends it once per stream, and a
// new connection to the same stream gets only the position until the cursor changes its shape.
static struct { pthread_mutex_t lock; uint8_t *bits; int w, h; } last_cursor = { .lock = PTHREAD_MUTEX_INITIALIZER };

static void cursor_from_last(struct ipd_pw *p) {
    pthread_mutex_lock(&last_cursor.lock);
    size_t n = (size_t)last_cursor.w * last_cursor.h * 4;
    if (last_cursor.bits && (p->cbits = malloc(n))) {
        memcpy(p->cbits, last_cursor.bits, n);
        p->cbits_cap = n;
        p->cw = last_cursor.w;
        p->ch = last_cursor.h;
    }
    pthread_mutex_unlock(&last_cursor.lock);
}

static void cursor_to_last(struct ipd_pw *p) {
    if (!p->cbits || p->cw <= 0) return;
    pthread_mutex_lock(&last_cursor.lock);
    free(last_cursor.bits);
    last_cursor.bits = p->cbits;
    last_cursor.w = p->cw;
    last_cursor.h = p->ch;
    p->cbits = NULL;
    pthread_mutex_unlock(&last_cursor.lock);
}

void ipd_pw_stop(struct ipd_pw *p) {
    if (!p) return;
    if (p->loop) pw_thread_loop_stop(p->loop);
    if (p->stream) pw_stream_destroy(p->stream);
    if (p->timer) pw_loop_destroy_source(pw_thread_loop_get_loop(p->loop), p->timer);
    if (p->core) pw_core_disconnect(p->core);
    if (p->context) pw_context_destroy(p->context);
    if (p->loop) pw_thread_loop_destroy(p->loop);
    cursor_to_last(p);
    free(p->frame);
    free(p->cbits);
    free(p);
}

// One format to offer; with modifiers: frames in the graphics card's memory.
static const struct spa_pod *offer(struct spa_pod_builder *b, struct ipd_pw *p, uint32_t format, const uint64_t *mods, int n) {
    struct spa_pod_frame f, c;
    spa_pod_builder_push_object(b, &f, SPA_TYPE_OBJECT_Format, SPA_PARAM_EnumFormat);
    spa_pod_builder_add(b, SPA_FORMAT_mediaType, SPA_POD_Id(SPA_MEDIA_TYPE_video),
        SPA_FORMAT_mediaSubtype, SPA_POD_Id(SPA_MEDIA_SUBTYPE_raw), 0);
    if (n > 0) {
        spa_pod_builder_add(b, SPA_FORMAT_VIDEO_format, SPA_POD_Id(format), 0);
        spa_pod_builder_prop(b, SPA_FORMAT_VIDEO_modifier, SPA_POD_PROP_FLAG_MANDATORY | SPA_POD_PROP_FLAG_DONT_FIXATE);
        spa_pod_builder_push_choice(b, &c, SPA_CHOICE_Enum, 0);
        spa_pod_builder_long(b, mods[0]); // the default
        for (int i = 0; i < n; i++) spa_pod_builder_long(b, mods[i]);
        spa_pod_builder_pop(b, &c);
    } else {
        spa_pod_builder_add(b, SPA_FORMAT_VIDEO_format, SPA_POD_CHOICE_ENUM_Id(3, SPA_VIDEO_FORMAT_BGRx, SPA_VIDEO_FORMAT_BGRx, SPA_VIDEO_FORMAT_BGRA), 0);
    }
    spa_pod_builder_add(b, SPA_FORMAT_VIDEO_size, SPA_POD_Rectangle(&SPA_RECTANGLE(p->want_w, p->want_h)),
        SPA_FORMAT_VIDEO_framerate, SPA_POD_Fraction(&SPA_FRACTION(0, 1)),
        SPA_FORMAT_VIDEO_maxFramerate,
        SPA_POD_CHOICE_RANGE_Fraction(&SPA_FRACTION(p->fps, 1), &SPA_FRACTION(0, 1), &SPA_FRACTION(p->fps, 1)), 0);
    return spa_pod_builder_pop(b, &f);
}

// Connects to node and waits (up to timeout_ms) for the first frame. NULL and err on failure.
// screen: a monitor of the computer (not a virtual one), whose frames may exist only in the graphics card.
struct ipd_pw *ipd_pw_start(uint32_t node, int w, int h, int fps, int screen, ipd_emit_fn emit, void *ctx, int timeout_ms, char *err, size_t errlen) {
    static int inited;
    if (!inited) {
        pw_init(NULL, NULL);
        inited = 1;
    }
    struct ipd_pw *p = calloc(1, sizeof *p);
    p->emit = emit;
    p->ctx = ctx;
    p->want_w = w;
    p->want_h = h;
    p->fps = fps > 0 ? fps : 60;
    p->interval_ns = 1000000000ull / p->fps;
    p->idle_ns = 500000000ull;
    cursor_from_last(p);
    p->loop = pw_thread_loop_new("ipd-pipewire", NULL);
    if (!p->loop) goto fail_msg;
    pw_thread_loop_lock(p->loop);
    p->context = pw_context_new(pw_thread_loop_get_loop(p->loop), NULL, 0);
    p->core = p->context ? pw_context_connect(p->context, NULL, 0) : NULL;
    if (!p->core) {
        pw_thread_loop_unlock(p->loop);
        snprintf(err, errlen, "cannot connect to PipeWire");
        ipd_pw_stop(p);
        return NULL;
    }
    pw_core_add_listener(p->core, &p->core_listener, &core_events, p);
    p->timer = pw_loop_add_timer(pw_thread_loop_get_loop(p->loop), on_timer, p);
    p->stream = pw_stream_new(p->core, "ipd-video",
        pw_properties_new(PW_KEY_MEDIA_TYPE, "Video", PW_KEY_MEDIA_CATEGORY, "Capture", PW_KEY_MEDIA_ROLE, "Screen", NULL));
    pw_stream_add_listener(p->stream, &p->stream_listener, &stream_events, p);
    static const uint32_t formats[2] = { SPA_VIDEO_FORMAT_BGRx, SPA_VIDEO_FORMAT_BGRA };
    static const uint32_t fourccs[2] = { IPD_FOURCC_XR24, IPD_FOURCC_AR24 };
    uint8_t buf[8192];
    struct spa_pod_builder b = SPA_POD_BUILDER_INIT(buf, sizeof buf);
    const struct spa_pod *params[3];
    int n = 0;
    for (int i = 0; screen && i < 2; i++) {
        uint64_t mods[128];
        int m = ipd_gl_modifiers(fourccs[i], mods, 128);
        if (m > 0) params[n++] = offer(&b, p, formats[i], mods, m);
    }
    params[n++] = offer(&b, p, 0, NULL, 0); // the size is ours to choose on the virtual monitor
    int r = pw_stream_connect(p->stream, PW_DIRECTION_INPUT, node,
        PW_STREAM_FLAG_AUTOCONNECT | PW_STREAM_FLAG_MAP_BUFFERS, params, n);
    if (r < 0) {
        pw_thread_loop_unlock(p->loop);
        snprintf(err, errlen, "cannot connect the stream: %s", spa_strerror(r));
        ipd_pw_stop(p);
        return NULL;
    }
    if (pw_thread_loop_start(p->loop) < 0) {
        pw_thread_loop_unlock(p->loop);
        snprintf(err, errlen, "cannot start the PipeWire thread");
        ipd_pw_stop(p);
        return NULL;
    }
    struct timespec deadline;
    pw_thread_loop_get_time(p->loop, &deadline, (int64_t)timeout_ms * SPA_NSEC_PER_MSEC);
    while (!p->have_frame && !p->failed) {
        if (pw_thread_loop_timed_wait_full(p->loop, &deadline) < 0) break;
    }
    int ok = p->have_frame && !p->failed;
    if (!ok) snprintf(err, errlen, "%s", p->failed ? p->err : "no frame from the monitor");
    pw_thread_loop_unlock(p->loop);
    if (!ok) {
        ipd_pw_stop(p);
        return NULL;
    }
    return p;
fail_msg:
    snprintf(err, errlen, "cannot create the PipeWire thread");
    free(p);
    return NULL;
}

// the stream died (target gone, PipeWire restarted)
int ipd_pw_failed(struct ipd_pw *p) {
    return p->failed;
}

// The cursor was on this monitor and has left it for another (never seen yet: not known to have left).
int ipd_pw_cursor_left(struct ipd_pw *p) {
    if (!p) return 0;
    pw_thread_loop_lock(p->loop);
    int left = p->cur_seen && !p->cur_visible;
    pw_thread_loop_unlock(p->loop);
    return left;
}

// send the current picture as soon as the frame time allows (a keyframe was asked for)
void ipd_pw_kick(struct ipd_pw *p) {
    pw_thread_loop_lock(p->loop);
    schedule(p);
    pw_thread_loop_unlock(p->loop);
}
