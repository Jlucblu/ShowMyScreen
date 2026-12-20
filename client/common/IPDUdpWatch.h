// Giving up on UDP in the middle of a session. Pure C, tested on the Mac (client/tests/test_udpwatch.c).
#pragma once
#include <stdbool.h>

// UDP is dead when nothing came over it for this long while TCP still brings messages (the host pings
// several times a second, and over UDP sends a probe once a second when no frame or audio goes).
#define IPD_UDP_GONE_S 3.0
// TCP counts as alive when its last message is this recent; with both silent it is a Wi-Fi blackout.
#define IPD_TCP_ALIVE_S 1.0
// ...and it must have flowed without a gap for this long: when the radio comes back, TCP's held-up
// messages arrive before the next UDP probe (up to 1 s away), which is no sign of a dead UDP path.
#define IPD_TCP_STEADY_S 2.0

// The longest gap between events (datagrams received, messages sent) in a window, for the host log: it
// tells whether the iPad stopped receiving (its radio dozing, the router holding packets) or only
// stopped sending.
typedef struct {
    double last; // the last event, 0 = none yet
    double max;  // the longest gap since the last take
} IPDGapMeter;

void ipd_gap_note(IPDGapMeter *m, double t);
// The longest gap of the window (a gap still going on included), in seconds; starts a new window.
double ipd_gap_take(IPDGapMeter *m, double now);

// Whether to probe the way up again: as UDP starts the client sends a probe datagram once a second until
// the host confirms with INPUT_UDP (then acknowledgements, NACKs and moves go over UDP). lastProbe 0: none.
bool ipd_up_probe_due(double now, double lastProbe, bool confirmed);

// lastDatagram 0: none yet (the start has its own fallback, counted from UDP_READY). tcpSince: when TCP's
// current unbroken run of messages began (no gap over IPD_TCP_ALIVE_S since).
bool ipd_udp_gone(double now, double lastDatagram, double lastTcp, double tcpSince);
