// Is the iPad's display layer keeping up? (R4 033: observe first.) AVSampleBufferDisplayLayer decodes the
// frames itself, so the client does not see decode times; readyForMoreMediaData goes NO when frames pile
// up inside it. Counted per frame handed over; the host log gets a line. Pure C, tested on the Mac
// (client/tests/test_layerwatch.c).
#pragma once
#include <stdbool.h>
#include <stddef.h>

typedef struct {
    double tenStart, minStart;            // the windows' starts (0: none yet)
    int tenFrames, tenNotReady, tenRun;   // the 10 s window: frames, not ready, its longest run
    int minFrames, minNotReady, minRun;   // the minute
    int run;                              // not ready frames in a row now
} IPDLayerWatch;

void ipd_layer_reset(IPDLayerWatch *w);
// A frame handed to the layer at `now` (s); ready: readyForMoreMediaData just before. Returns true with a
// log line in `out`: every 10 s if the layer was not ready at all in them, and every minute in any case.
bool ipd_layer_note(IPDLayerWatch *w, double now, bool ready, char *out, size_t n);
