// The host's statistics line (Stats::report in host/src/session.rs), taken apart for the menu:
// "Wi-Fi · UDP · 1664×1248 · 60 fps  11.6/14 Mbit/s  latency 7.2 ms (p95 10.4)  capture+encode 2.4 ms  rtt 3.2 ms
// dropped 0", its words in the client's language. Pure C, tested on the Mac (client/tests/test_statsline.c).
#pragma once

#include <stdbool.h>

typedef struct {
    char link[16], transport[16]; // "Wi-Fi" or "USB", "UDP" or "TCP"
    int w, h;                     // the stream's size, 0: an older host does not say
    int fps, dropped;
    double mbps, target;          // now, and what the encoder aims at
    double latency, p95, encode, rtt; // ms
} IPDStatsLine;

// false (and *out zeroed) if the line is not one of these.
bool ipd_stats_parse(const char *line, IPDStatsLine *out);
