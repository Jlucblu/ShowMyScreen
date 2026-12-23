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

static void a_choice_this_build_lacks_is_off(void) {
    for (int i = 0; i < IPD_SLEEP_CHOICES; i++) CHECK(ipd_sleep_known(ipd_sleep_choices[i]) == ipd_sleep_choices[i]);
    CHECK(ipd_sleep_known(2) == 0); // from a test build
    CHECK(ipd_sleep_known(-15) == 0);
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
    a_choice_this_build_lacks_is_off();
    off_never_warns();
    waits_until_the_last_minute();
    counts_down_the_last_minute();
    then_ends();
    if (failures) { printf("test_sleep: %d failed\n", failures); return 1; }
    printf("test_sleep: all passed\n");
    return 0;
}
