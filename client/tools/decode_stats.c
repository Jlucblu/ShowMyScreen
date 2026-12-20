#include "decode_stats.h"
#include <stdlib.h>

double ipd_sched_start(IPDSchedule *s, double due) {
    double start = s->prevDone > due ? s->prevDone : due;
    s->lag = start - due;
    return start;
}

void ipd_sched_done(IPDSchedule *s, double done) { s->prevDone = done; }

bool ipd_decode_steady(const IPDMinute *m, int n, double period) {
    if (n <= 0) return false;
    for (int i = 0; i < n; i++)
        if (m[i].p95 > 0.8 * period) return false;
    return m[n - 1].lagEnd - m[0].lagEnd <= period;
}

static int cmp(const void *a, const void *b) {
    double x = *(const double *)a, y = *(const double *)b;
    return x < y ? -1 : x > y;
}

double ipd_p95(double *v, int n) {
    if (n <= 0) return 0;
    qsort(v, (size_t)n, sizeof *v, cmp);
    return v[n * 95 / 100];
}
