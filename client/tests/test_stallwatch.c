// Tests for the pause watch (R4 033): make -C client test
#include "IPDStallWatch.h"
#include <stdio.h>
#include <string.h>

static int failed;
#define CHECK(c) do { if (!(c)) { printf("FAIL  %s:%d %s\n", __FILE__, __LINE__, #c); failed = 1; } } while (0)

static void t_quiet_without_pauses(void) {
    IPDStallWatch w;
    ipd_stall_reset(&w);
    char s[200];
    int lines = 0;
    for (int i = 0; i < 2100; i++) lines += ipd_stall_note(&w, IPD_STALL_READ, 0.009, 100 + i / 100.0, s, sizeof s);
    CHECK(lines == 0);
    printf("ok    quiet_without_pauses\n");
}

static void t_a_pause_is_told_by_its_place(void) {
    IPDStallWatch w;
    ipd_stall_reset(&w);
    char s[200] = "";
    int lines = 0;
    for (int i = 0; i <= 1000; i++) {
        double t = 100 + i / 100.0;
        lines += ipd_stall_note(&w, IPD_STALL_LAYER, i == 600 ? 0.083 : 0.002, t, s, sizeof s);
        if (i < 1000) lines += ipd_stall_note(&w, IPD_STALL_READ, 0.009, t, s, sizeof s);
    }
    CHECK(lines == 1);
    CHECK(strstr(s, "waiting for data 0 (longest 9 ms") != NULL);
    CHECK(strstr(s, "layer 1 (longest 83 ms, 4.0 s ago)") != NULL);
    // the next window starts clean
    lines = 0;
    for (int i = 1; i <= 1100; i++) lines += ipd_stall_note(&w, IPD_STALL_LAYER, 0.002, 110 + i / 100.0, s, sizeof s);
    CHECK(lines == 0);
    printf("ok    a_pause_is_told_by_its_place\n");
}

static void t_a_short_buffer_is_not_overrun(void) {
    IPDStallWatch w;
    ipd_stall_reset(&w);
    char s[40];
    ipd_stall_note(&w, IPD_STALL_READ, 0.1, 100, s, sizeof s);
    CHECK(ipd_stall_note(&w, IPD_STALL_READ, 0.1, 111, s, sizeof s));
    CHECK(strlen(s) < sizeof s);
    printf("ok    a_short_buffer_is_not_overrun\n");
}

int main(void) {
    t_quiet_without_pauses();
    t_a_pause_is_told_by_its_place();
    t_a_short_buffer_is_not_overrun();
    if (!failed) printf("stallwatch: all passed\n");
    return failed;
}
