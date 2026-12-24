// The disconnect timer (menu): after the chosen time the session ends, so that the iPad can lock instead of draining
// its battery unattended. In the last IPD_SLEEP_WARN_S seconds of that time the iPad asks whether to go on.
#pragma once
#include <stddef.h>

#define IPD_SLEEP_WARN_S 60

typedef enum { IPD_SLEEP_OFF, IPD_SLEEP_WAITING, IPD_SLEEP_WARNING, IPD_SLEEP_EXPIRED } IPDSleepPhase;

// The menu's choices in minutes: off (0), 15, 30, 60, 120; a test build (make DEV=1) also has 2.
#ifdef IPD_DEV
#define IPD_SLEEP_CHOICES 6
#else
#define IPD_SLEEP_CHOICES 5
#endif
extern const int ipd_sleep_choices[IPD_SLEEP_CHOICES];
// The timer is for one session. What is left of it as the next one starts: 0 (off) after a pick, with another
// computer (anew) or more than 2 minutes after the last session; a short break by itself (the cable came
// out, the computer's screens slept) keeps it, or the iPad left alone would never lock.
int ipd_sleep_kept(int minutes, int anew, double gap);

// Where the timer stands `now` (seconds) for a period started at `from`. secondsLeft: until the end, rounded up
// (over 60 while waiting, 60..1 while warning), 0 otherwise.
IPDSleepPhase ipd_sleep_phase(int minutes, double from, double now, int *secondsLeft);

// Seconds from `now` until secondsLeft changes (over 0, at most 1): when to look again during the countdown.
double ipd_sleep_tick(int minutes, double from, double now);

// "m:ss", or "h:mm:ss" from an hour on (negative counts as 0); cut to fit n.
void ipd_sleep_format(int seconds, char *out, size_t n);
