// The audio jitter buffer (common/IPDJitter.c): bursts are absorbed by playing slightly faster, not by
// throwing audio away.
#include "IPDJitter.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

static int failures;
#define CHECK(c, ...) do { if (!(c)) { failures++; printf("FAIL %s:%d: ", __FILE__, __LINE__); printf(__VA_ARGS__); printf("\n"); } } while (0)

enum { RATE = 48000, CH = 2, MS = RATE / 1000 * CH /* samples per ms */, BLOCK = 256 /* frames per render */ };

// a triangle wave stepping by exactly 1 per frame (0..16384..0): continuous, so a skip, a repeat or a click
// shows as a step other than ±1 (or, while speeding up, more than 1.02)
static uint64_t produced;
static int16_t tri(uint64_t k) { int v = (int)((k + 16384) % 32768) - 16384; return (int16_t)(v < 0 ? -v : v); }
static void feed(IPDJitter *j, int ms) {
    int16_t buf[MS * 10];
    while (ms > 0) {
        int n = ms >= 10 ? 10 : ms;
        for (int i = 0; i < n * MS / CH; i++) {
            int16_t v = tri(produced++);
            buf[i * CH] = v; buf[i * CH + 1] = v;
        }
        CHECK(ipd_jitter_write(j, buf, (uint64_t)n * MS), "write refused");
        ms -= n;
    }
}
static int16_t out[BLOCK * CH];
static void render(IPDJitter *j) { ipd_jitter_read(j, out, BLOCK); }
static double fillMs(IPDJitter *j) { return ipd_jitter_fill(j) / (double)MS; }

// steady stream at the target: plays every sample, in order, nothing skipped or sped up
static void steady(void) {
    IPDJitter *j = ipd_jitter_new(RATE, CH);
    produced = 0;
    feed(j, 1);
    feed(j, 40);
    int prev = -1;
    for (int b = 0; b < 1200; b++) {
        feed(j, b % 3 != 2 ? 5 : 6); // 16 ms per 3 renders of 256 frames: exactly the playback rate
        render(j);
        for (int i = 0; i < BLOCK; i++) {
            int v = out[i * CH];
            if (prev < 0 && v == 0) continue; // priming
            if (prev >= 0 && abs(v - prev) != 1) { CHECK(0, "steady: render %d frame %d is %d after %d", b, i, v, prev); b = 1200; break; }
            prev = v;
        }
    }
    IPDJitterStats s = ipd_jitter_take_stats(j, RATE);
    CHECK(s.skips == 0 && s.speedups == 0 && s.underruns == 0, "steady: %u skips %u speedups %u underruns", s.skips, s.speedups, s.underruns);
    ipd_jitter_free(j);
}

// a 100 ms burst on top of the target: caught up by playing faster, nothing thrown away, the output stays
// continuous (each sample at most a little above the one before), and the fill comes back to the target
static void burst(void) {
    IPDJitter *j = ipd_jitter_new(RATE, CH);
    produced = 0;
    feed(j, 30);
    render(j);
    feed(j, 100);
    int prev = -1, maxStep = 0, back = -1;
    for (int b = 0; b < 8000; b++) {
        render(j);
        for (int i = 0; i < BLOCK; i++) {
            int v = out[i * CH];
            CHECK(out[i * CH + 1] == v, "burst: channels differ");
            if (prev >= 0 && abs(v - prev) > maxStep) maxStep = abs(v - prev);
            prev = v;
        }
        // keep the producer at the nominal rate: 5.33 ms per render
        if (b % 3 != 2) feed(j, 5); else feed(j, 6);
        if (back < 0 && fillMs(j) <= 60) back = b;
    }
    IPDJitterStats s = ipd_jitter_take_stats(j, RATE);
    CHECK(s.skips == 0, "burst: %u skips (%.0f ms)", s.skips, s.skippedMs);
    CHECK(s.speedups >= 1, "burst: no speed-up");
    CHECK(s.caughtMs > 60, "burst: caught up only %.0f ms", s.caughtMs);
    CHECK(maxStep <= 2, "burst: a jump of %d samples in the output", maxStep);
    CHECK(back > 0, "burst: the fill never came back (%.0f ms)", fillMs(j));
    // 0.5 %: 100 ms takes ~20 s = ~3750 renders; slow enough not to be heard as a change of pitch
    CHECK(back > 2500 && back < 5000, "burst: back to the target after %d renders", back);
    ipd_jitter_free(j);
}

// a surplus past the slack (hundreds of ms) is still cut at once: latency must not stay huge
static void huge(void) {
    IPDJitter *j = ipd_jitter_new(RATE, CH);
    produced = 0;
    feed(j, 30);
    render(j);
    feed(j, 300);
    render(j);
    IPDJitterStats s = ipd_jitter_take_stats(j, RATE);
    CHECK(s.skips == 1, "huge: %u skips", s.skips);
    CHECK(fillMs(j) < 60, "huge: still %.0f ms queued", fillMs(j));
    ipd_jitter_free(j);
}

// underrun: silence, then waits for the (now larger) target before playing again
static void underrun(void) {
    IPDJitter *j = ipd_jitter_new(RATE, CH);
    produced = 0;
    feed(j, 50);
    for (int b = 0; b < 10; b++) render(j); // 53 ms played, 50 ms queued: runs dry in the 10th
    IPDJitterStats s = ipd_jitter_take_stats(j, RATE);
    CHECK(s.underruns == 1, "underrun: %u", s.underruns);
    CHECK(fabs(s.targetMs - 60) < 0.5, "underrun: target %.1f ms", s.targetMs);
    feed(j, 50);
    render(j);
    CHECK(out[0] == 0 && out[BLOCK * CH - 1] == 0, "underrun: played before the target was queued");
    feed(j, 15);
    render(j);
    CHECK(out[BLOCK * CH - 1] != 0, "underrun: still silent with 65 ms queued");
    ipd_jitter_free(j);
}

// a pure tone sped up stays a clean tone: no clicks (sample-to-sample change bounded by the tone's own)
static void tone(void) {
    IPDJitter *j = ipd_jitter_new(RATE, CH);
    int16_t buf[MS * 10];
    double ph = 0, w = 2 * M_PI * 1000.0 / RATE;
    int maxD = 0, prev = 0, first = 1;
    for (int b = 0; b < 600; b++) {
        int n = b == 0 ? 130 : (b % 3 != 2 ? 5 : 6);
        while (n > 0) {
            int k = n >= 10 ? 10 : n;
            for (int i = 0; i < k * MS / CH; i++) { int16_t v = (int16_t)(sin(ph) * 10000); ph += w; buf[i * CH] = buf[i * CH + 1] = v; }
            ipd_jitter_write(j, buf, (uint64_t)k * MS);
            n -= k;
        }
        render(j);
        for (int i = 0; i < BLOCK; i++) {
            int v = out[i * CH];
            if (!first && abs(v - prev) > maxD) maxD = abs(v - prev);
            prev = v; first = 0;
        }
    }
    IPDJitterStats s = ipd_jitter_take_stats(j, RATE);
    // 1 kHz at 10000 changes by at most 10000·w ≈ 1309 per sample; 0.5 % faster ≈ 1315
    CHECK(maxD < 1330, "tone: a click of %d", maxD);
    CHECK(s.speedups >= 1 && s.skips == 0, "tone: %u speed-ups, %u skips", s.speedups, s.skips);
    ipd_jitter_free(j);
}

// After a speed-up the stream plays sample for sample again: a fractional read position left over would
// keep interpolating, a low-pass that dulls the treble (a tone at half the sample rate all but vanishes).
static void exact_after_speedup(void) {
    IPDJitter *j = ipd_jitter_new(RATE, CH);
    int16_t buf[MS * 10];
    uint64_t k = 0;
    int bad = 0, checked = 0;
    for (int b = 0; b < 8000; b++) {
        int n = b == 0 ? 80 : (b % 3 != 2 ? 5 : 6); // a 50 ms surplus, then the nominal rate
        while (n > 0) {
            int m = n >= 10 ? 10 : n;
            for (int i = 0; i < m * MS / CH; i++, k++) buf[i * CH] = buf[i * CH + 1] = k & 1 ? 10000 : -10000;
            ipd_jitter_write(j, buf, (uint64_t)m * MS);
            n -= m;
        }
        render(j);
        if (b >= 7000) {
            for (int i = 0; i < BLOCK * CH; i++, checked++) if (abs(out[i]) != 10000) bad++;
        }
    }
    IPDJitterStats s = ipd_jitter_take_stats(j, RATE);
    CHECK(s.speedups >= 1, "exact: no speed-up");
    CHECK(bad == 0, "exact: %d of %d samples interpolated after the speed-up", bad, checked);
    ipd_jitter_free(j);
}

// Opposite full-scale transitions in both channels exercise both signs of the product.
static void extremes(void) {
    IPDJitter *j = ipd_jitter_new(RATE, CH);
    int16_t buf[80 * MS];
    for (int i = 0; i < 80 * MS / CH; i++) {
        buf[i * CH] = i & 1 ? INT16_MAX : INT16_MIN;
        buf[i * CH + 1] = i & 1 ? INT16_MIN : INT16_MAX;
    }
    CHECK(ipd_jitter_write(j, buf, 80 * MS), "extremes: write refused");
    render(j);
    CHECK(ipd_jitter_take_stats(j, RATE).speedups == 1, "extremes: no speed-up");
    for (int i = 0; i < BLOCK; i++) {
        uint32_t pos = i * 65864u;
        int64_t f = pos & 0xffff;
        for (int c = 0; c < CH; c++) {
            int k = (pos >> 16) * CH + c;
            int expected = (int)((buf[k] * (65536 - f) + buf[k + CH] * f) >> 16);
            CHECK(out[i * CH + c] == expected, "extremes: frame %d channel %d", i, c);
        }
    }
    ipd_jitter_free(j);
}

// after an underrun the larger target is kept for 30 s of calm, not ten seconds: on the iPad's Wi-Fi
// a late burst comes every minute or so, and a target that fell back at once ran dry again
static void comes_down_slowly(void) {
    IPDJitter *j = ipd_jitter_new(RATE, CH);
    produced = 0;
    feed(j, 50);
    for (int b = 0; b < 10; b++) render(j); // runs dry: target 60
    feed(j, 65);
    double t = 0, at = -1;
    for (int b = 0; b < 10000 && at < 0; b++) { // 53 s
        render(j);
        feed(j, b % 3 != 2 ? 5 : 6);
        t += BLOCK / (double)RATE;
        if (ipd_jitter_take_stats(j, RATE).targetMs < 55) at = t;
    }
    CHECK(at > 25 && at < 35, "slowly: the target came back to 50 ms after %.1f s", at);
    ipd_jitter_free(j);
}

// arrivals: the longest wait between two packets and the waits over 50 ms, reset by taking the stats;
// a reset arrival clock (pause, new stream) does not count the time in between
static void arrivals(void) {
    IPDJitter *j = ipd_jitter_new(RATE, CH);
    ipd_jitter_arrival(j, 1.000);
    ipd_jitter_arrival(j, 1.010);
    ipd_jitter_arrival(j, 1.130); // 120 ms
    ipd_jitter_arrival(j, 1.200); // 70 ms
    ipd_jitter_arrival(j, 1.240);
    IPDJitterStats s = ipd_jitter_take_stats(j, RATE);
    CHECK(fabs(s.maxWaitMs - 120) < 0.5 && s.longWaits == 2, "arrivals: longest %.1f ms, %u over 50 ms", s.maxWaitMs, s.longWaits);
    s = ipd_jitter_take_stats(j, RATE);
    CHECK(s.maxWaitMs == 0 && s.longWaits == 0, "arrivals: not reset");
    ipd_jitter_arrival_reset(j);
    ipd_jitter_arrival(j, 9.0);
    ipd_jitter_arrival(j, 9.02);
    s = ipd_jitter_take_stats(j, RATE);
    CHECK(fabs(s.maxWaitMs - 20) < 0.5 && s.longWaits == 0, "arrivals: after a reset %.1f ms, %u", s.maxWaitMs, s.longWaits);
    ipd_jitter_free(j);
}

// The target follows the longest wait between packets seen in the last 105-120 s (plus 10 ms): after one
// 140 ms wait a buffer that came back to 50 ms would run dry at the next one. A stall of seconds is no
// jitter a buffer could cover, and is not followed.
static void follows_waits(void) {
    IPDJitter *j = ipd_jitter_new(RATE, CH);
    double t = 100;
    for (int i = 0; i < 100; i++) ipd_jitter_arrival(j, t += 0.010);
    ipd_jitter_arrival(j, t += 0.140);
    render(j);
    IPDJitterStats s = ipd_jitter_take_stats(j, RATE);
    CHECK(fabs(s.targetMs - 150) < 1, "waits: target %.1f ms after a 140 ms wait", s.targetMs);
    ipd_jitter_arrival(j, t += 2.0); // a stall: ignored
    for (int i = 0; i < 100; i++) ipd_jitter_arrival(j, t += 0.010);
    render(j);
    s = ipd_jitter_take_stats(j, RATE);
    CHECK(fabs(s.targetMs - 150) < 1, "waits: target %.1f ms after a 2 s stall", s.targetMs);
    // on the iPad's Wi-Fi such waits come back every minute or two: a buffer that forgot one after 30 s
    // ran dry at the next (80 of 88 underruns on 2026-12-19)
    for (int i = 0; i < 10000; i++) ipd_jitter_arrival(j, t += 0.010); // 103 s after the wait
    render(j);
    CHECK(fabs(ipd_jitter_take_stats(j, RATE).targetMs - 150) < 1, "waits: forgotten too early");
    for (int i = 0; i < 1800; i++) ipd_jitter_arrival(j, t += 0.010); // 121 s after the wait
    render(j);
    CHECK(fabs(ipd_jitter_take_stats(j, RATE).targetMs - 50) < 1, "waits: target %.1f ms 121 s later", ipd_jitter_take_stats(j, RATE).targetMs);
    IPDJitter *k = ipd_jitter_new(RATE, CH);
    t = 0;
    for (int i = 0; i < 10; i++) ipd_jitter_arrival(k, t += 0.010);
    ipd_jitter_arrival(k, t += 0.290); // longer than the 200 ms the target may reach
    render(k);
    CHECK(fabs(ipd_jitter_take_stats(k, RATE).targetMs - 200) < 1, "waits: target not capped at 200 ms");
    ipd_jitter_free(k);
    ipd_jitter_free(j);
}

// Wi-Fi as the iPad sees it: packets every 10 ms, but every 3 s nothing for 140 ms and then all of them at
// once. One underrun at the first such wait, none after it.
static void wifi_bursts(void) {
    IPDJitter *j = ipd_jitter_new(RATE, CH);
    produced = 0;
    double now = 0, nextPacket = 0, heldSince = -1;
    int held = 0;
    for (int b = 0; b < 60 * RATE / BLOCK; b++) { // a minute
        now += BLOCK / (double)RATE;
        while (nextPacket <= now) {
            int inWait = fmod(nextPacket, 3.0) > 2.0 && fmod(nextPacket, 3.0) < 2.140;
            if (inWait) { if (heldSince < 0) heldSince = nextPacket; held++; }
            else {
                for (; held > 0; held--) { ipd_jitter_arrival(j, nextPacket); feed(j, 10); }
                heldSince = -1;
                ipd_jitter_arrival(j, nextPacket);
                feed(j, 10);
            }
            nextPacket += 0.010;
        }
        render(j);
    }
    IPDJitterStats s = ipd_jitter_take_stats(j, RATE);
    CHECK(s.underruns <= 1, "bursts: %u underruns in a minute", s.underruns);
    ipd_jitter_free(j);
}

// An underrun does not click: the sound fades out over the last ms before the silence and fades in
// again after it, instead of jumping between full level and zero.
static void fades(void) {
    IPDJitter *j = ipd_jitter_new(RATE, CH);
    int16_t buf[MS * 10];
    for (int i = 0; i < MS * 10; i++) buf[i] = 10000;
    for (int i = 0; i < 5; i++) ipd_jitter_write(j, buf, MS * 10); // 50 ms of a constant level
    int maxStep = 0, prev = 0;
    for (int b = 0; b < 10; b++) { // runs dry in the 10th
        render(j);
        for (int i = 0; i < BLOCK; i++) { int v = out[i * CH]; if (b && abs(v - prev) > maxStep) maxStep = abs(v - prev); prev = v; }
    }
    CHECK(ipd_jitter_take_stats(j, RATE).underruns == 1, "fades: no underrun");
    // 96 frames were left to fade out over (10000 / 96 = 104 a step): far from a jump of 10000
    CHECK(maxStep < 200, "fades: a step of %d going silent", maxStep);
    for (int i = 0; i < 7; i++) ipd_jitter_write(j, buf, MS * 10); // 70 ms: over the 60 ms target
    maxStep = 0;
    for (int b = 0; b < 3; b++) {
        render(j);
        for (int i = 0; i < BLOCK; i++) { int v = out[i * CH]; if (abs(v - prev) > maxStep) maxStep = abs(v - prev); prev = v; }
    }
    CHECK(prev == 10000, "fades: level %d after the fade-in", prev);
    CHECK(maxStep < 100, "fades: a step of %d coming back", maxStep);
    ipd_jitter_free(j);
}

int main(void) {
    arrivals();
    extremes(); exact_after_speedup();
    steady(); burst(); huge(); underrun(); tone(); comes_down_slowly();
    follows_waits(); wifi_bursts(); fades();
    printf(failures ? "jitter: %d FAILED\n" : "jitter: all passed\n", failures);
    return failures != 0;
}
