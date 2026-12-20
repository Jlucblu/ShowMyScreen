#include "IPDUdpWatch.h"

bool ipd_udp_gone(double now, double lastDatagram, double lastTcp, double tcpSince) {
    return lastDatagram > 0 && now - lastDatagram > IPD_UDP_GONE_S && now - lastTcp < IPD_TCP_ALIVE_S &&
           now - tcpSince >= IPD_TCP_STEADY_S;
}

void ipd_gap_note(IPDGapMeter *m, double t) {
    if (m->last > 0 && t - m->last > m->max) m->max = t - m->last;
    m->last = t;
}

double ipd_gap_take(IPDGapMeter *m, double now) {
    double g = m->max;
    if (m->last > 0 && now - m->last > g) g = now - m->last;
    m->max = 0;
    return g;
}

bool ipd_up_probe_due(double now, double lastProbe, bool confirmed) {
    return !confirmed && (lastProbe <= 0 || now - lastProbe >= 1.0);
}
