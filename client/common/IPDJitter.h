// Jitter buffer for streamed audio: a lock-free single-producer / single-consumer ring of s16 samples,
// read by the audio render callback. Wi-Fi delivers in bursts (nothing for 100 ms, then everything at
// once), so the reader keeps a target fill and corrects both ways:
//  - underrun: play silence until the target is queued again, and raise the target (up to 200 ms);
//  - surplus: play 0.5 % faster (linear interpolation) until the fill is back at the target, which
//    is inaudible, instead of throwing a chunk away; only a surplus over 150 ms is still cut at once.
// The target drops back by 10 ms after each 30 s without an underrun (down to 50 ms). It is also kept
// above the longest wait between packets of the last 105-120 s (plus 10 ms, waits over 0.5 s left out):
// the cushion an underrun builds is then not played away before the next such wait.
// An underrun fades out over what is left and fades in again over 5 ms, instead of a click.
#pragma once
#include <stdatomic.h>
#include <stdbool.h>
#include <stdint.h>

typedef struct {
    int16_t *buf;
    uint64_t cap;
    _Atomic uint64_t w, r;
    uint32_t channels;
    // touched only by the reader; sample counts include all channels
    uint64_t target, targetMin, targetMax, step, catchUp, slack, calmLimit, calm;
    bool priming, fast;
    uint32_t pos; // fractional read position between buf[r] and the next frame, 16.16
    uint32_t fadeLen, fadeIn; // frames of a fade-in; frames of it still to go (after an underrun)
    // diagnostics, taken by ipd_jitter_take_stats
    _Atomic uint32_t underruns, skips, speedups;
    _Atomic uint64_t statsTarget;
    _Atomic uint64_t skipped, caught; // samples thrown away / saved by playing faster
    double lastArrival;               // writer only: when the last packet came, 0 = none yet
    double bucketStart;               // writer only: when the current 15 s began
    uint32_t bucketsUs[8];            // writer only: the longest wait of each 15 s, [0] the current one
    _Atomic uint64_t waitTarget;      // the target those waits ask for, in samples (0: none)
    uint32_t rate;
    _Atomic uint32_t maxWaitUs, longWaits;
} IPDJitter;

typedef struct {
    uint32_t underruns, skips, speedups;
    double skippedMs, caughtMs, targetMs;
    double maxWaitMs;   // longest wait between two packets
    uint32_t longWaits; // waits over 50 ms
} IPDJitterStats;

IPDJitter *ipd_jitter_new(uint32_t rate, uint32_t channels);
void ipd_jitter_free(IPDJitter *j);
// Writer: queues n samples (interleaved); false when there is no room (the chunk is dropped).
bool ipd_jitter_write(IPDJitter *j, const int16_t *src, uint64_t n);
// Writer: a packet arrived at `now` (seconds, any monotonic clock): times the wait since the one before.
void ipd_jitter_arrival(IPDJitter *j, double now);
// Writer: the next arrival starts timing afresh (after a pause or a new stream).
void ipd_jitter_arrival_reset(IPDJitter *j);
// Reader: fills `frames` frames of output.
void ipd_jitter_read(IPDJitter *j, int16_t *out, uint32_t frames);
// Samples queued now.
uint64_t ipd_jitter_fill(IPDJitter *j);
// Counters since the last call (reset), and the current target.
IPDJitterStats ipd_jitter_take_stats(IPDJitter *j, uint32_t rate);
