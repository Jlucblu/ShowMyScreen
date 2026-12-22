#include "IPDLayerWatch.h"
#include <stdio.h>
#include <string.h>

void ipd_layer_reset(IPDLayerWatch *w) { memset(w, 0, sizeof *w); }

bool ipd_layer_note(IPDLayerWatch *w, double now, bool ready, char *out, size_t n) {
    if (!w->tenStart) w->tenStart = now;
    if (!w->minStart) w->minStart = now;
    w->run = ready ? 0 : w->run + 1;
    w->tenFrames++;
    w->minFrames++;
    if (!ready) { w->tenNotReady++; w->minNotReady++; }
    if (w->run > w->tenRun) w->tenRun = w->run;
    if (w->run > w->minRun) w->minRun = w->run;
    bool line = false;
    if (now - w->minStart >= 60) {
        snprintf(out, n, "display 60 s: the layer not ready for %d of %d frames (longest run %d)", w->minNotReady, w->minFrames, w->minRun);
        line = true;
        w->minStart = now;
        w->minFrames = w->minNotReady = w->minRun = 0;
        w->tenStart = now; // the minute's line covers these 10 s too
        w->tenFrames = w->tenNotReady = w->tenRun = 0;
    } else if (now - w->tenStart >= 10) {
        if (w->tenNotReady) {
            snprintf(out, n, "display 10 s: the layer not ready for %d of %d frames (longest run %d)", w->tenNotReady, w->tenFrames, w->tenRun);
            line = true;
        }
        w->tenStart = now;
        w->tenFrames = w->tenNotReady = w->tenRun = 0;
    }
    return line;
}
