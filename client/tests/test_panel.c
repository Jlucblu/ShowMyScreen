// The floating panel's geometry (ios/IPDPanel.c), after ui-sketches/002 and 004.
#include "IPDPanel.h"
#include <stdio.h>

static int failures;
#define CHECK(c) do { if (!(c)) { printf("FAIL  %s:%d  %s\n", __FILE__, __LINE__, #c); failures++; } } while (0)
static const float W = 1024, H = 768;

static void t_nearest(void) {
    CHECK(ipd_panel_nearest_side(512, 0, W, H) == IPD_SIDE_TOP);
    CHECK(ipd_panel_nearest_side(1024, 384, W, H) == IPD_SIDE_RIGHT);
    CHECK(ipd_panel_nearest_side(512, 768, W, H) == IPD_SIDE_BOTTOM);
    CHECK(ipd_panel_nearest_side(0, 384, W, H) == IPD_SIDE_LEFT);
    CHECK(ipd_panel_nearest_side(95, 35, W, H) == IPD_SIDE_TOP);   // near a corner: the closer edge
    CHECK(ipd_panel_nearest_side(20, 130, W, H) == IPD_SIDE_LEFT);
    CHECK(ipd_panel_nearest_side(512, 384, W, H) == IPD_SIDE_TOP); // the middle: a tie goes to the first
}

static void t_fixed_side_wins(void) {
    CHECK(ipd_panel_side(IPD_SIDE_NEAREST, 20, 384, W, H) == IPD_SIDE_LEFT);
    CHECK(ipd_panel_side(IPD_SIDE_BOTTOM, 20, 384, W, H) == IPD_SIDE_BOTTOM);
    CHECK(ipd_panel_side(9, 20, 384, W, H) == IPD_SIDE_LEFT); // an unknown setting: the nearest edge
}

static void t_frames(void) {
    for (int side = 0; side < 4; side++) {
        IPDPanelFrame f = ipd_panel_frame(side, 5, W, H);
        CHECK(f.x >= 12 && f.y >= 12 && f.x + f.w <= W - 12 && f.y + f.h <= H - 12);
        float len = 5 * IPD_PANEL_BUTTON + 16;
        if (side == IPD_SIDE_TOP || side == IPD_SIDE_BOTTOM) CHECK(f.w == len && f.h == IPD_PANEL_THICK);
        else CHECK(f.h == len && f.w == IPD_PANEL_THICK);
    }
    IPDPanelFrame t = ipd_panel_frame(IPD_SIDE_TOP, 5, W, H);
    CHECK(t.y == 12 && t.x + t.w / 2 == W / 2); // centred on its edge
    IPDPanelFrame r = ipd_panel_frame(IPD_SIDE_RIGHT, 5, W, H);
    CHECK(r.x == W - 12 - IPD_PANEL_THICK && r.y + r.h / 2 == H / 2);
    IPDPanelFrame b = ipd_panel_frame(IPD_SIDE_BOTTOM, 5, W, H);
    CHECK(b.y == H - 12 - IPD_PANEL_THICK);
    IPDPanelFrame l = ipd_panel_frame(IPD_SIDE_LEFT, 5, W, H);
    CHECK(l.x == 12);
    IPDPanelFrame big = ipd_panel_frame(IPD_SIDE_LEFT, 40, W, H); // longer than the screen: kept inside it
    CHECK(big.y >= 12 && big.y + big.h <= H - 12);
}

static void t_rate_steps(void) {
    const int cable[] = {8, 20, 40}, wifi[] = {8, 14, 20}, one[] = {8};
    CHECK(ipd_rate_next(8, cable, 3) == 20 && ipd_rate_next(20, cable, 3) == 40 && ipd_rate_next(40, cable, 3) == 8);
    CHECK(ipd_rate_next(8, wifi, 3) == 14 && ipd_rate_next(14, wifi, 3) == 20 && ipd_rate_next(20, wifi, 3) == 8);
    CHECK(ipd_rate_next(8, one, 1) == 8);
    CHECK(ipd_rate_next(12, cable, 3) == 20); // a host started with a cap of its own
    CHECK(ipd_rate_tap(8, 0, wifi, 3) == 14 && ipd_rate_tap(20, 0, wifi, 3) == IPD_RATE_AUTO);
    CHECK(ipd_rate_tap(11, 1, wifi, 3) == 8 && ipd_rate_tap(40, 1, cable, 3) == 8);
    CHECK(ipd_rate_tap(20, -1, wifi, 3) == 8); // a host without the mode
    // automatic is for both links, whatever step each had
    CHECK(ipd_rate_want(true, 0, 14, 8, wifi, 3) == IPD_RATE_AUTO && ipd_rate_want(true, 0, 20, 20, cable, 3) == IPD_RATE_AUTO);
    CHECK(ipd_rate_want(true, 1, 14, 8, wifi, 3) == 0); // already on
    CHECK(ipd_rate_want(true, -1, 14, 8, wifi, 3) == 14); // a host without the mode: the link's own step
    // off: each link has its own step
    CHECK(ipd_rate_want(false, 0, 14, 8, wifi, 3) == 14 && ipd_rate_want(false, 0, 8, 20, cable, 3) == 8);
    CHECK(ipd_rate_want(false, 0, 8, 8, wifi, 3) == 0);  // the host's own is the same
    CHECK(ipd_rate_want(false, 0, 0, 8, wifi, 3) == 0);  // nothing chosen
    CHECK(ipd_rate_want(false, 0, 40, 8, wifi, 3) == 0); // no such step here
}

int main(void) {
    t_nearest();
    t_fixed_side_wins();
    t_frames();
    t_rate_steps();
    if (failures) { printf("%d check(s) failed\n", failures); return 1; }
    printf("panel: all passed\n");
    return 0;
}
