#include "IPDJitter.h"
#include <stdlib.h>
#include <string.h>

// the floor was 30 ms: on the iPad's Wi-Fi the target kept falling back to it and the next late burst
// emptied the buffer (a short dropout) every minute or so
static const double kTargetMinSec = 0.050, kTargetMaxSec = 0.200, kTargetStepSec = 0.010;
static const double kCatchUpSec = 0.020; // surplus that starts playing faster
static const double kSlackSec = 0.150;   // surplus that is cut at once
// calm time before the target comes down a step: at 10 s the target fell back to the floor between two
// late bursts (about one a minute on the iPad's Wi-Fi) and the next one ran it dry
static const double kCalmSec = 30.0;
// 1.005 in 16.16: 0.5 % faster, ~9 cents, 5 ms caught up per second. 2 % (a third of a semitone) was
// heard as an out-of-tune instrument on held notes (strings, wind).
static const uint32_t kFastStep = 65864;
static const double kWaitBucketSec = 15.0; // waits are remembered for 7-8 of these: 105-120 s
#define kWaitBuckets ((int)(sizeof ((IPDJitter *)0)->bucketsUs / sizeof (uint32_t)))
static const double kWaitMarginSec = 0.010;
static const double kWaitIgnoreSec = 0.5;  // a stall, not jitter: no buffer worth its delay covers it
static const double kFadeSec = 0.005;

IPDJitter *ipd_jitter_new(uint32_t rate, uint32_t channels) {
    if (!rate || !channels) return NULL;
    IPDJitter *j = calloc(1, sizeof *j);
    if (!j) return NULL;
    j->channels = channels;
    j->rate = rate;
    j->fadeLen = (uint32_t)(rate * kFadeSec);
    j->cap = (uint64_t)rate * channels; // one second
    j->buf = calloc(j->cap, sizeof(int16_t));
    if (!j->buf) { free(j); return NULL; }
    j->targetMin = j->target = (uint64_t)(rate * kTargetMinSec) * channels;
    atomic_init(&j->statsTarget, j->target);
    j->targetMax = (uint64_t)(rate * kTargetMaxSec) * channels;
    j->step = (uint64_t)(rate * kTargetStepSec) * channels;
    j->catchUp = (uint64_t)(rate * kCatchUpSec) * channels;
    j->slack = (uint64_t)(rate * kSlackSec) * channels;
    j->calmLimit = (uint64_t)(rate * kCalmSec) * channels;
    j->priming = true;
    return j;
}

void ipd_jitter_free(IPDJitter *j) {
    if (!j) return;
    free(j->buf);
    free(j);
}

bool ipd_jitter_write(IPDJitter *j, const int16_t *src, uint64_t n) {
    uint64_t w = atomic_load_explicit(&j->w, memory_order_relaxed);
    uint64_t r = atomic_load_explicit(&j->r, memory_order_acquire);
    if (n > j->cap - (w - r)) return false;
    size_t index = w % j->cap;
    size_t first = j->cap - index;
    if (first > n) first = n;
    if (first) memcpy(j->buf + index, src, first * sizeof(*src));
    if (n > first) memcpy(j->buf, src + first, (n - first) * sizeof(*src));
    atomic_store_explicit(&j->w, w + n, memory_order_release);
    return true;
}

uint64_t ipd_jitter_fill(IPDJitter *j) {
    return atomic_load_explicit(&j->w, memory_order_acquire) - atomic_load_explicit(&j->r, memory_order_acquire);
}

void ipd_jitter_read(IPDJitter *j, int16_t *out, uint32_t frames) {
    uint32_t ch = j->channels;
    uint64_t need = (uint64_t)frames * ch;
    uint64_t w = atomic_load_explicit(&j->w, memory_order_acquire);
    uint64_t r = atomic_load_explicit(&j->r, memory_order_relaxed);
    uint64_t fill = w - r;
    uint64_t target = j->target, waits = atomic_load_explicit(&j->waitTarget, memory_order_relaxed);
    if (waits > target) target = waits > j->targetMax ? j->targetMax : waits;
    atomic_store_explicit(&j->statsTarget, target, memory_order_relaxed);
    if (j->priming) {
        if (fill < target) { memset(out, 0, need * sizeof(int16_t)); return; }
        j->priming = false;
    }
    if (fill > target + j->slack) { // far behind: cut
        atomic_fetch_add_explicit(&j->skips, 1, memory_order_relaxed);
        atomic_fetch_add_explicit(&j->skipped, fill - target, memory_order_relaxed);
        r = w - target; fill = target; j->pos = 0; j->fast = false;
    }
    if (!j->fast && fill > target + j->catchUp) {
        j->fast = true;
        atomic_fetch_add_explicit(&j->speedups, 1, memory_order_relaxed);
    } else if (j->fast && fill <= target) {
        j->fast = false;
    }
    // A speed-up that ended between two samples runs on until the position lands on one (a few ms at most):
    // interpolating at a fixed fraction from then on would be a low-pass that dulls the treble.
    bool landing = !j->fast && j->pos;
    uint32_t inc = j->fast || landing ? kFastStep : 65536;
    uint64_t avail = fill / ch; // frames
    uint64_t pos = j->pos;      // 16.16, frames from r
    size_t index = r % j->cap;
    uint32_t i = 0;
    if (!j->fast && !pos) {
        i = avail < frames ? (uint32_t)avail : frames;
        size_t count = (size_t)i * ch;
        size_t first = j->cap - index;
        if (first > count) first = count;
        if (first) memcpy(out, j->buf + index, first * sizeof(*out));
        if (count > first) memcpy(out + first, j->buf, (count - first) * sizeof(*out));
        pos = (uint64_t)i << 16;
    } else {
        size_t cap = j->cap;
        for (; i < frames; i++) {
            uint64_t k = pos >> 16;
            uint32_t f = (uint32_t)(pos & 0xffff);
            if (k + (f ? 1 : 0) >= avail) break;
            size_t next = index + ch;
            if (next >= cap) next -= cap;
            for (uint32_t c = 0; c < ch; c++) {
                int32_t x = j->buf[index];
                int32_t y = f ? j->buf[next] : x;
                out[i * ch + c] = (int16_t)(x + (((y - x) * (int64_t)f) >> 16));
                if (++index == cap) index = 0;
                if (++next == cap) next = 0;
            }
            pos += inc;
            if ((pos >> 16) == k + 2) index = next; // advanced an extra frame
            if (landing && (pos & 0xffff) < kFastStep - 65536) { // just passed a sample: snap onto it
                pos &= ~(uint64_t)0xffff;
                inc = 65536;
                landing = false;
            }
        }
    }
    uint64_t used = (pos >> 16) * ch;
    if (used > fill) used = fill;
    if (j->fast && used > (uint64_t)i * ch) atomic_fetch_add_explicit(&j->caught, used - (uint64_t)i * ch, memory_order_relaxed);
    j->pos = (uint32_t)(pos & 0xffff);
    if (j->fadeIn && i) { // coming back after an underrun
        for (uint32_t m = 0; m < i && j->fadeIn; m++, j->fadeIn--) {
            int32_t num = (int32_t)(j->fadeLen - j->fadeIn + 1), den = (int32_t)j->fadeLen + 1;
            for (uint32_t c = 0; c < ch; c++) out[m * ch + c] = (int16_t)(out[m * ch + c] * num / den);
        }
    }
    if (i < frames) {
        uint32_t n = i < j->fadeLen ? i : j->fadeLen; // fade out what is left, not a jump to silence
        for (uint32_t m = 0; m < n; m++) {
            int32_t num = (int32_t)(n - m), den = (int32_t)n + 1;
            for (uint32_t c = 0; c < ch; c++) out[(i - n + m) * ch + c] = (int16_t)(out[(i - n + m) * ch + c] * num / den);
        }
        j->fadeIn = j->fadeLen;
        memset(out + (uint64_t)i * ch, 0, (need - (uint64_t)i * ch) * sizeof(int16_t));
        used = fill; // whatever was left is spent
        j->pos = 0;
        j->fast = false;
        j->priming = true; // underrun: wait for the buffer to refill, and keep a bigger cushion
        atomic_fetch_add_explicit(&j->underruns, 1, memory_order_relaxed);
        if (j->target + j->step <= j->targetMax) j->target += j->step;
        j->calm = 0;
    } else if ((j->calm += need) >= j->calmLimit) {
        j->calm = 0;
        if (j->target >= j->targetMin + j->step) j->target -= j->step;
    }
    target = j->target;
    if (waits > target) target = waits > j->targetMax ? j->targetMax : waits;
    atomic_store_explicit(&j->statsTarget, target, memory_order_relaxed);
    atomic_store_explicit(&j->r, r + used, memory_order_release);
}

void ipd_jitter_arrival(IPDJitter *j, double now) {
    if (j->lastArrival > 0) {
        double wait = now - j->lastArrival;
        uint32_t us = wait <= 0 ? 0 : wait >= 4000 ? UINT32_MAX : (uint32_t)(wait * 1e6 + 0.5);
        uint32_t cur = atomic_load_explicit(&j->maxWaitUs, memory_order_relaxed);
        while (us > cur && !atomic_compare_exchange_weak_explicit(&j->maxWaitUs, &cur, us, memory_order_relaxed, memory_order_relaxed)) {}
        if (wait > 0.050) atomic_fetch_add_explicit(&j->longWaits, 1, memory_order_relaxed);
        if (wait <= kWaitIgnoreSec && us > j->bucketsUs[0]) j->bucketsUs[0] = us;
    }
    j->lastArrival = now;
    if (j->bucketStart <= 0) j->bucketStart = now;
    else if (now - j->bucketStart >= kWaitBucketSec) { // a new 15 s: the older ones move down, the oldest goes
        int steps = (int)((now - j->bucketStart) / kWaitBucketSec); // more than one after a long silence
        if (steps > kWaitBuckets) steps = kWaitBuckets;
        memmove(j->bucketsUs + steps, j->bucketsUs, (kWaitBuckets - steps) * sizeof (uint32_t));
        memset(j->bucketsUs, 0, steps * sizeof (uint32_t));
        j->bucketStart = now;
    }
    uint32_t longest = 0;
    for (int i = 0; i < kWaitBuckets; i++) if (j->bucketsUs[i] > longest) longest = j->bucketsUs[i];
    uint64_t want = longest ? (uint64_t)((longest / 1e6 + kWaitMarginSec) * j->rate) * j->channels : 0;
    atomic_store_explicit(&j->waitTarget, want, memory_order_relaxed);
}

void ipd_jitter_arrival_reset(IPDJitter *j) { j->lastArrival = 0; }

IPDJitterStats ipd_jitter_take_stats(IPDJitter *j, uint32_t rate) {
    double perMs = rate * j->channels / 1000.0;
    IPDJitterStats s = {
        .underruns = atomic_exchange(&j->underruns, 0),
        .skips = atomic_exchange(&j->skips, 0),
        .speedups = atomic_exchange(&j->speedups, 0),
        .longWaits = atomic_exchange(&j->longWaits, 0),
    };
    s.maxWaitMs = atomic_exchange(&j->maxWaitUs, 0) / 1000.0;
    s.skippedMs = atomic_exchange(&j->skipped, 0) / perMs;
    s.caughtMs = atomic_exchange(&j->caught, 0) / perMs;
    s.targetMs = atomic_load_explicit(&j->statsTarget, memory_order_relaxed) / perMs;
    return s;
}
