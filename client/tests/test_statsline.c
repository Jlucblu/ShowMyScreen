#include "IPDStatsLine.h"
#include <math.h>
#include <stdio.h>
#include <string.h>

static int failures;
#define CHECK(c) do { if (!(c)) { printf("FAIL %s:%d: %s\n", __FILE__, __LINE__, #c); failures++; } } while (0)
#define NEAR(a, b) CHECK(fabs((a) - (b)) < 1e-6)

static const char *en = "Wi-Fi · UDP · 1664×1248 · 60 fps  11.6/14 Mbit/s  latency 7.2 ms (p95 10.4)  capture+encode 2.4 ms  rtt 3.2 ms  dropped 5";
static const char *ru = "USB · TCP · 1280×960 · 59 fps  0.3/40 Мбит/с  задержка 4.1 мс (p95 6.3)  захват+кодер 2.0 мс  rtt 1.1 мс  пропущено 0";

static void reads_every_number(void) {
    IPDStatsLine s;
    CHECK(ipd_stats_parse(en, &s));
    CHECK(!strcmp(s.link, "Wi-Fi") && !strcmp(s.transport, "UDP"));
    CHECK(s.w == 1664 && s.h == 1248 && s.fps == 60 && s.dropped == 5);
    NEAR(s.mbps, 11.6); NEAR(s.target, 14); NEAR(s.latency, 7.2); NEAR(s.p95, 10.4); NEAR(s.encode, 2.4); NEAR(s.rtt, 3.2);
}

static void in_russian_too(void) {
    IPDStatsLine s;
    CHECK(ipd_stats_parse(ru, &s));
    CHECK(!strcmp(s.link, "USB") && !strcmp(s.transport, "TCP"));
    CHECK(s.w == 1280 && s.h == 960 && s.fps == 59 && s.dropped == 0);
    NEAR(s.mbps, 0.3); NEAR(s.target, 40); NEAR(s.latency, 4.1); NEAR(s.p95, 6.3); NEAR(s.encode, 2); NEAR(s.rtt, 1.1);
}

static void an_older_host_without_the_size(void) {
    IPDStatsLine s;
    CHECK(ipd_stats_parse("Wi-Fi · UDP · 60 fps  8.0/8 Mbit/s  latency 7.2 ms (p95 9.0)  capture+encode 2.4 ms  rtt 3.2 ms  dropped 0", &s));
    CHECK(s.w == 0 && s.h == 0 && s.fps == 60);
    NEAR(s.mbps, 8); NEAR(s.p95, 9);
}

static void anything_else_is_refused(void) {
    IPDStatsLine s;
    CHECK(!ipd_stats_parse(NULL, &s));
    CHECK(!ipd_stats_parse("", &s));
    CHECK(!ipd_stats_parse("Waiting for host", &s));
    CHECK(!ipd_stats_parse("a link name much longer than the field · UDP · 60 fps", &s));
    CHECK(s.link[0] == 0 && s.fps == 0);
    // cut anywhere: never a crash, and never taken for a whole line without its last number
    char cut[256];
    for (size_t n = 0; n + 1 < strlen(en); n++) {
        memcpy(cut, en, n);
        cut[n] = 0;
        CHECK(!ipd_stats_parse(cut, &s));
    }
    CHECK(ipd_stats_parse("Wi-Fi · UDP · 99999999999999999999×1 · 60 fps  1.0/1 Mbit/s  latency 1.0 ms (p95 1.0)  capture+encode 1.0 ms  rtt 1.0 ms  dropped 0", &s));
    CHECK(s.w == 999999); // held, no overflow
}

int main(void) {
    reads_every_number();
    in_russian_too();
    an_older_host_without_the_size();
    anything_else_is_refused();
    if (failures) { printf("test_statsline: %d failed\n", failures); return 1; }
    printf("test_statsline: all passed\n");
    return 0;
}
