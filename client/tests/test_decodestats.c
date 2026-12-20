// The decoder bench's schedule and verdict (client/tools/decode_stats.c).
#include "decode_stats.h"
#include <stdio.h>

static int failures;
#define CHECK(c) do { if (!(c)) { printf("FAIL  %s:%d  %s\n", __FILE__, __LINE__, #c); failures++; } } while (0)

static const double P = 1000.0 / 60; // ms

static void schedule(void) {
    // a frame starts at its due time or when the one before is done, whichever is later
    IPDSchedule s = {0};
    CHECK(ipd_sched_start(&s, 0) == 0);
    ipd_sched_done(&s, 10);              // 10 ms decode: on time
    CHECK(ipd_sched_start(&s, P) == P);
    ipd_sched_done(&s, P + 30);          // a 30 ms keyframe: the next one starts late
    CHECK(ipd_sched_start(&s, 2 * P) == P + 30);
    CHECK(s.lag > 13.3 && s.lag < 13.4); // behind by 30 - P
    ipd_sched_done(&s, P + 30 + 2);      // a quick 2 ms frame: done before the next one is due
    CHECK(ipd_sched_start(&s, 3 * P) == 3 * P); // caught up
    CHECK(s.lag == 0);
}

static void verdict(void) {
    // every minute's P-frame p95 within 80 % of the period, the backlog not growing: steady
    IPDMinute ok[3] = {{12.0, 0, 0}, {12.5, 0, 2}, {13.0, 1, 3}};
    CHECK(ipd_decode_steady(ok, 3, P));
    // p95 over 13.3 ms in a minute (1664x1248 measured 15): not steady
    IPDMinute slow[2] = {{12.0, 0, 0}, {15.0, 0, 0}};
    CHECK(!ipd_decode_steady(slow, 2, P));
    // the backlog grows by more than a frame from the first minute to the last: not steady (warming up)
    IPDMinute drift[3] = {{12.0, 0, 1}, {12.5, 5, 10}, {13.0, 20, 40}};
    CHECK(!ipd_decode_steady(drift, 3, P));
    CHECK(!ipd_decode_steady(ok, 0, P)); // nothing measured: no verdict
}

static void p95(void) {
    double v[20];
    for (int i = 0; i < 20; i++) v[i] = 20 - i; // 20 .. 1
    CHECK(ipd_p95(v, 20) == 20); // index 19 of 20 sorted
    double w[100];
    for (int i = 0; i < 100; i++) w[i] = i;
    CHECK(ipd_p95(w, 100) == 95);
    CHECK(ipd_p95(w, 0) == 0);
}

int main(void) {
    schedule();
    verdict();
    p95();
    if (failures) { printf("%d check(s) failed\n", failures); return 1; }
    printf("decodestats: all passed\n");
    return 0;
}
