#include "IPDStallWatch.h"
#include <stdio.h>
#include <string.h>

void ipd_stall_reset(IPDStallWatch *w) { memset(w, 0, sizeof *w); }

bool ipd_stall_note(IPDStallWatch *w, IPDStallKind kind, double took, double now, char *out, size_t n) {
    if (!w->start) w->start = now;
    if (took > IPD_STALL_S) w->count[kind]++;
    if (took > w->max[kind]) { w->max[kind] = took; w->maxAt[kind] = now; }
    if (now - w->start < 10) return false;
    bool line = false;
    for (int i = 0; i < IPD_STALL_KINDS; i++) line |= w->count[i] > 0;
    if (line) {
        static const char *const names[IPD_STALL_KINDS] = {"waiting for data", "layer", "handling"};
        size_t at = (size_t)snprintf(out, n, "pauses over %.0f ms in 10 s:", IPD_STALL_S * 1000);
        for (int i = 0; i < IPD_STALL_KINDS && at < n; i++)
            at += (size_t)snprintf(out + at, n - at, "%s %s %d (longest %.0f ms, %.1f s ago)", i ? "," : "", names[i],
                                   w->count[i], w->max[i] * 1000, w->max[i] > 0 ? now - w->maxAt[i] : 0.0);
    }
    ipd_stall_reset(w);
    w->start = now;
    return line;
}
