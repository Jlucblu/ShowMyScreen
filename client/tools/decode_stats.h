// The decoder bench's schedule and verdict (client/tools/decode_bench.m). Pure C, tested on the Mac
// (client/tests/test_decodestats.c). Times in ms.
#pragma once
#include <stdbool.h>

// Frames due every period: each starts at its due time or when the one before is done, whichever is later.
typedef struct {
    double prevDone; // when the last frame was done (0 = none yet)
    double lag;      // how far behind its due time the last frame started
} IPDSchedule;

double ipd_sched_start(IPDSchedule *s, double due); // when the frame due at `due` can start
void ipd_sched_done(IPDSchedule *s, double done);

// One minute of a long run.
typedef struct {
    double p95;    // P-frame decode time, 95th percentile
    double lagMax; // the largest lag in the minute
    double lagEnd; // the lag at its end
} IPDMinute;

// Steady: every minute's P-frame p95 within 80 % of the period, and the backlog at the end of the run no
// more than a frame behind where the first minute ended (it does not grow as the iPad warms up).
bool ipd_decode_steady(const IPDMinute *m, int n, double period);

// The 95th percentile of v (sorted in place); 0 for none.
double ipd_p95(double *v, int n);
