// Where does the stream stop? (R4 033.) Over the cable one thread reads the socket and hands the frames to
// the display layer: a pause there holds video and sound alike, and the host drops frames meanwhile
// (2026-12-22: 70-110 ms, about once in 10 s). Timed here: waiting for data (the pause is before the iPad),
// the layer taking a frame (the pause is the layer's), the whole handling of a message. Pure C, tested on
// the Mac (client/tests/test_stallwatch.c).
#pragma once
#include <stdbool.h>
#include <stddef.h>

typedef enum { IPD_STALL_READ, IPD_STALL_LAYER, IPD_STALL_HANDLE, IPD_STALL_KINDS } IPDStallKind;
#define IPD_STALL_S 0.040 // longer than this is a pause (sound packets come every 10 ms, frames every 17)

typedef struct {
    double start;                   // the window's start (0: none yet)
    int count[IPD_STALL_KINDS];     // pauses in the window
    double max[IPD_STALL_KINDS];    // the longest (s), also below IPD_STALL_S
    double maxAt[IPD_STALL_KINDS];  // when it ended
} IPDStallWatch;

void ipd_stall_reset(IPDStallWatch *w);
// Something of this kind took `took` s and ended at `now`. Returns true with a log line in `out` every 10 s
// if there was a pause in them.
bool ipd_stall_note(IPDStallWatch *w, IPDStallKind kind, double took, double now, char *out, size_t n);
