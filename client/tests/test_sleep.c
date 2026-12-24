#include "IPDSleepTimer.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int failures;
#define CHECK(c) do { if (!(c)) { printf("FAIL %s:%d: %s\n", __FILE__, __LINE__, #c); failures++; } } while (0)

static void the_choices_start_with_off_and_grow(void) {
    CHECK(ipd_sleep_choices[0] == 0);
    for (int i = 1; i < IPD_SLEEP_CHOICES; i++) CHECK(ipd_sleep_choices[i] > ipd_sleep_choices[i - 1]);
}

static void a_new_session_starts_with_off(void) {
    CHECK(ipd_sleep_kept(30, 1, 0) == 0);     // a computer was picked, or another one took over
    CHECK(ipd_sleep_kept(30, 0, 121) == 0);   // back after a long time
}

static void a_short_break_keeps_the_timer(void) {
    CHECK(ipd_sleep_kept(30, 0, 0) == 30);    // no break: the cable took over from Wi-Fi
    CHECK(ipd_sleep_kept(30, 0, 5) == 30);    // the cable came out, on over Wi-Fi
    CHECK(ipd_sleep_kept(30, 0, 120) == 30);
    CHECK(ipd_sleep_kept(0, 0, 5) == 0);
}

static void off_never_warns(void) {
    int left = -1;
    CHECK(ipd_sleep_phase(0, 0, 1e6, &left) == IPD_SLEEP_OFF);
}

static void waits_until_the_last_minute(void) {
    int left = 0;
    // 30 min from t=100: the end is at 1900, the warning a minute before it
    CHECK(ipd_sleep_phase(30, 100, 100, &left) == IPD_SLEEP_WAITING);
    CHECK(left == 1800);
    CHECK(ipd_sleep_phase(30, 100, 1839.2, &left) == IPD_SLEEP_WAITING);
    CHECK(left == 61); // over 60 while waiting: the look at the warning is never due in 0 s
}

static void counts_down_the_last_minute(void) {
    int left = 0;
    CHECK(ipd_sleep_phase(30, 100, 1840, &left) == IPD_SLEEP_WARNING);
    CHECK(left == IPD_SLEEP_WARN_S);
    CHECK(ipd_sleep_phase(30, 100, 1840.5, &left) == IPD_SLEEP_WARNING);
    CHECK(left == 60); // rounded up: the question never shows 0 before the end
    CHECK(ipd_sleep_phase(30, 100, 1899.1, &left) == IPD_SLEEP_WARNING);
    CHECK(left == 1);
}

// Each look comes as the number changes, so the last ones are not skipped or late: 2, 1, the end.
static void every_second_shows_its_number(void) {
    int left = 0, expect = IPD_SLEEP_WARN_S;
    double now = 1840.37; // the first look is late by a part of a second
    while (ipd_sleep_phase(30, 100, now, &left) == IPD_SLEEP_WARNING) {
        CHECK(left == expect);
        expect--;
        double wait = ipd_sleep_tick(30, 100, now);
        CHECK(wait > 0 && wait <= 1);
        now += wait + 0.004; // timers fire a little late
    }
    CHECK(expect == 0);
    CHECK(now >= 1900 && now < 1900.01);
}

static void then_ends(void) {
    int left = 7;
    CHECK(ipd_sleep_phase(30, 100, 1900, &left) == IPD_SLEEP_EXPIRED);
    CHECK(left == 0);
    CHECK(ipd_sleep_phase(15, 0, 1e6, &left) == IPD_SLEEP_EXPIRED);
}

static void formats_the_time_left(void) {
    char b[16];
    ipd_sleep_format(0, b, sizeof b);      CHECK(!strcmp(b, "0:00"));
    ipd_sleep_format(59, b, sizeof b);     CHECK(!strcmp(b, "0:59"));
    ipd_sleep_format(14 * 60 + 32, b, sizeof b); CHECK(!strcmp(b, "14:32"));
    ipd_sleep_format(3600, b, sizeof b);   CHECK(!strcmp(b, "1:00:00"));
    ipd_sleep_format(2 * 3600 + 61, b, sizeof b); CHECK(!strcmp(b, "2:01:01"));
    ipd_sleep_format(-5, b, sizeof b);     CHECK(!strcmp(b, "0:00"));
    char small[3];
    ipd_sleep_format(14 * 60, small, sizeof small); CHECK(strlen(small) == 2); // cut, never overrun
}

int main(void) {
    formats_the_time_left();
    the_choices_start_with_off_and_grow();
    a_new_session_starts_with_off();
    a_short_break_keeps_the_timer();
    off_never_warns();
    waits_until_the_last_minute();
    counts_down_the_last_minute();
    every_second_shows_its_number();
    then_ends();
    if (failures) { printf("test_sleep: %d failed\n", failures); return 1; }
    printf("test_sleep: all passed\n");
    return 0;
}
