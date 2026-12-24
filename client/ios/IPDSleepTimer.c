#include "IPDSleepTimer.h"
#include <math.h>
#include <stdio.h>

#ifdef IPD_DEV
const int ipd_sleep_choices[IPD_SLEEP_CHOICES] = {0, 2, 15, 30, 60, 120};
#else
const int ipd_sleep_choices[IPD_SLEEP_CHOICES] = {0, 15, 30, 60, 120};
#endif

int ipd_sleep_kept(int minutes, int anew, double gap) {
    return anew || gap > 120 ? 0 : minutes;
}

IPDSleepPhase ipd_sleep_phase(int minutes, double from, double now, int *secondsLeft) {
    *secondsLeft = 0;
    if (minutes <= 0) return IPD_SLEEP_OFF;
    double left = from + minutes * 60.0 - now;
    if (left <= 0) return IPD_SLEEP_EXPIRED;
    *secondsLeft = (int)ceil(left);
    return *secondsLeft > IPD_SLEEP_WARN_S ? IPD_SLEEP_WAITING : IPD_SLEEP_WARNING;
}

double ipd_sleep_tick(int minutes, double from, double now) {
    double left = from + minutes * 60.0 - now;
    return left - (ceil(left) - 1);
}

void ipd_sleep_format(int seconds, char *out, size_t n) {
    if (seconds < 0) seconds = 0;
    int h = seconds / 3600, m = seconds / 60 % 60, s = seconds % 60;
    if (h) snprintf(out, n, "%d:%02d:%02d", h, m, s);
    else snprintf(out, n, "%d:%02d", m, s);
}
