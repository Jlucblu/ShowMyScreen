// Tests for the display layer watch (R4 033, observing first): make -C client test
#include "IPDLayerWatch.h"
#include <stdio.h>
#include <string.h>

static int failed;
#define CHECK(c) do { if (!(c)) { printf("FAIL  %s:%d %s\n", __FILE__, __LINE__, #c); failed = 1; } } while (0)

// 60 fps from t0 for n frames; not ready for the frames in [from, to)
static int feed(IPDLayerWatch *w, double t0, int n, int from, int to, char lines[][160], int max) {
    int k = 0;
    char buf[160];
    for (int i = 0; i < n; i++)
        if (ipd_layer_note(w, t0 + i / 60.0, !(i >= from && i < to), buf, sizeof buf) && k < max) strcpy(lines[k++], buf);
    return k;
}

static void t_quiet_when_the_layer_keeps_up(void) {
    IPDLayerWatch w;
    ipd_layer_reset(&w);
    char lines[8][160];
    int k = feed(&w, 100, 59 * 60, -1, -1, lines, 8); // 59 s
    CHECK(k == 0);
    printf("ok    quiet_when_the_layer_keeps_up\n");
}

static void t_a_minute_summary_always(void) {
    IPDLayerWatch w;
    ipd_layer_reset(&w);
    char lines[8][160];
    int k = feed(&w, 100, 61 * 60, -1, -1, lines, 8);
    CHECK(k == 1);
    CHECK(k == 1 && strstr(lines[0], "60 s") && strstr(lines[0], "0 of 36"));
    printf("ok    a_minute_summary_always\n");
}

static void t_a_backlog_is_reported_within_ten_seconds(void) {
    IPDLayerWatch w;
    ipd_layer_reset(&w);
    char lines[8][160];
    int k = feed(&w, 100, 11 * 60, 120, 135, lines, 8); // 15 frames in a row at 2 s
    CHECK(k == 1);
    CHECK(k == 1 && strstr(lines[0], "15 of 6") && strstr(lines[0], "longest run 15"));
    printf("ok    a_backlog_is_reported_within_ten_seconds\n");
}

int main(void) {
    t_quiet_when_the_layer_keeps_up();
    t_a_minute_summary_always();
    t_a_backlog_is_reported_within_ten_seconds();
    if (!failed) printf("layerwatch: all passed\n");
    return failed;
}
