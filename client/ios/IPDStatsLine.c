#include "IPDStatsLine.h"
#include <stddef.h>
#include <string.h>

static const char SEP[] = " \xC2\xB7 ", TIMES[] = "\xC3\x97"; // " · " and "×"

// The next number at or after p (by hand: strtod reads the decimal point by the locale); returns what follows it.
static const char *number(const char *p, double *v) {
    if (!p) return NULL;
    while (*p && (*p < '0' || *p > '9')) p++;
    if (!*p) return NULL;
    double x = 0, unit = 1;
    for (; *p >= '0' && *p <= '9'; p++) if ((x = x * 10 + (*p - '0')) > 999999) x = 999999;
    if (*p == '.') for (p++; *p >= '0' && *p <= '9'; p++) x += (*p - '0') * (unit /= 10);
    *v = x;
    return p;
}

// The text up to the next " · "; returns what follows it.
static const char *word(const char *p, char *out, size_t size) {
    const char *end = p ? strstr(p, SEP) : NULL;
    if (!end || end == p || (size_t)(end - p) >= size) return NULL;
    memcpy(out, p, (size_t)(end - p));
    out[end - p] = 0;
    return end + sizeof SEP - 1;
}

bool ipd_stats_parse(const char *line, IPDStatsLine *out) {
    memset(out, 0, sizeof *out);
    IPDStatsLine s = {0};
    double a = 0, b = 0, fps = 0, dropped = 0;
    const char *p = word(word(line, s.link, sizeof s.link), s.transport, sizeof s.transport);
    p = number(p, &a);
    if (p && !strncmp(p, TIMES, sizeof TIMES - 1)) {
        p = number(p, &b);
        s.w = (int)a;
        s.h = (int)b;
        p = number(p, &fps);
    } else {
        fps = a;
    }
    p = number(p, &s.mbps);
    if (!p || *p != '/') return false;
    p = number(p, &s.target);
    p = number(p, &s.latency);
    if (p) p = strstr(p, "(p95 ");
    p = number(p ? p + 5 : NULL, &s.p95);
    p = number(p, &s.encode);
    p = number(p, &s.rtt);
    p = number(p, &dropped);
    if (!p) return false;
    s.fps = (int)fps;
    s.dropped = (int)dropped;
    *out = s;
    return true;
}
