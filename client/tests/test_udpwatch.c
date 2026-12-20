// When the client gives up on UDP in the middle of a session (common/IPDUdpWatch.c).
#include "IPDUdpWatch.h"
#include <stdio.h>

static int failures;
#define CHECK(c) do { if (!(c)) { printf("FAIL  %s:%d  %s\n", __FILE__, __LINE__, #c); failures++; } } while (0)

static void gap_meter(void) {
    IPDGapMeter m = {0};
    CHECK(ipd_gap_take(&m, 10.0) == 0); // nothing yet: no gap to speak of
    ipd_gap_note(&m, 10.0);
    ipd_gap_note(&m, 10.1);
    ipd_gap_note(&m, 11.3); // 1.2 s
    ipd_gap_note(&m, 11.4);
    double g = ipd_gap_take(&m, 11.5);
    CHECK(g > 1.19 && g < 1.21);
    // taken: the next window starts over, and a gap still going on counts
    ipd_gap_note(&m, 12.0);
    g = ipd_gap_take(&m, 14.0);
    CHECK(g > 1.99 && g < 2.01);
}

static void up_probe(void) {
    // as UDP starts (the host's first datagram) the client probes the way up, once a second, until the host
    // says INPUT_UDP
    CHECK(ipd_up_probe_due(10.0, 0, false));
    CHECK(!ipd_up_probe_due(10.5, 10.0, false));
    CHECK(ipd_up_probe_due(11.0, 10.0, false));
    CHECK(!ipd_up_probe_due(20.0, 10.0, true)); // confirmed: no more
}

int main(void) {
    gap_meter();
    up_probe();
    // datagrams flowing (the host also sends a probe once a second when nothing else goes): stay
    CHECK(!ipd_udp_gone(100.0, 99.5, 99.9, 50.0));
    // nothing over UDP for 3 s while TCP has kept coming for longer than 2 s: UDP is dead, back to TCP
    CHECK(ipd_udp_gone(103.1, 100.0, 102.9, 50.0));
    CHECK(!ipd_udp_gone(102.9, 100.0, 102.8, 50.0)); // not yet 3 s
    // the whole Wi-Fi dropped out (TCP silent too): a blackout, not a dead UDP path — wait
    CHECK(!ipd_udp_gone(104.0, 100.0, 101.0, 50.0));
    // the radio is back: TCP's held-up messages come first, the next UDP probe may be up to 1 s away —
    // not dead yet (TCP alive again only since 104.0)
    CHECK(!ipd_udp_gone(104.5, 100.0, 104.5, 104.0));
    CHECK(!ipd_udp_gone(105.9, 100.0, 105.9, 104.0));
    // TCP has flowed for 2 s since then and still no datagram: now it is dead
    CHECK(ipd_udp_gone(106.1, 100.0, 106.0, 104.0));
    // nothing over UDP yet: the start has its own fallback (counted from UDP_READY)
    CHECK(!ipd_udp_gone(110.0, 0, 109.9, 50.0));
    if (failures) { printf("%d check(s) failed\n", failures); return 1; }
    printf("udpwatch: all passed\n");
    return 0;
}
