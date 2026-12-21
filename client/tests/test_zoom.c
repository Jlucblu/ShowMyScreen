// Pinch-to-zoom geometry (ios/IPDZoom.c).
#include "IPDZoom.h"
#include <math.h>
#include <stdio.h>

static int failures;
#define CHECK(c) do { if (!(c)) { printf("FAIL  %s:%d  %s\n", __FILE__, __LINE__, #c); failures++; } } while (0)
#define NEAR(a, b) (fabsf((a) - (b)) < 0.01f)
static const float W = 1024, H = 768;

// the picture point under a screen point
static float qx(IPDZoom z, float sx) { return (sx - z.tx) / z.scale; }
static float qy(IPDZoom z, float sy) { return (sy - z.ty) / z.scale; }

static void t_no_change(void) {
    IPDPinch p;
    ipd_pinch_begin(&p, ipd_zoom_identity(), 300, 200, 100);
    IPDZoom z = ipd_pinch_update(&p, 300, 200, 100, W, H);
    CHECK(NEAR(z.scale, 1) && NEAR(z.tx, 0) && NEAR(z.ty, 0));
    CHECK(!ipd_zoom_zoomed(z));
}

static void t_zooms_at_the_fingers(void) {
    IPDPinch p;
    ipd_pinch_begin(&p, ipd_zoom_identity(), 400, 300, 100);
    IPDZoom z = ipd_pinch_update(&p, 400, 300, 200, W, H); // spread doubled
    CHECK(NEAR(z.scale, 2));
    CHECK(NEAR(qx(z, 400), 400) && NEAR(qy(z, 300), 300)); // the point between the fingers stays under them
    CHECK(ipd_zoom_zoomed(z));
}

static void t_pans_while_the_fingers_stay(void) {
    IPDPinch p;
    ipd_pinch_begin(&p, ipd_zoom_identity(), 400, 300, 100);
    IPDZoom z = ipd_pinch_update(&p, 400, 300, 200, W, H);
    ipd_pinch_begin(&p, z, 400, 300, 200);           // a second pinch, same spread
    IPDZoom m = ipd_pinch_update(&p, 450, 320, 200, W, H); // the fingers moved together
    CHECK(NEAR(m.scale, 2) && NEAR(m.tx, z.tx + 50) && NEAR(m.ty, z.ty + 20));
}

static void t_limits(void) {
    IPDPinch p;
    ipd_pinch_begin(&p, ipd_zoom_identity(), 512, 384, 100);
    CHECK(NEAR(ipd_pinch_update(&p, 512, 384, 1000, W, H).scale, IPD_ZOOM_MAX));
    IPDZoom small = ipd_pinch_update(&p, 512, 384, 40, W, H); // pinched below 1:1: stays at 1:1
    CHECK(NEAR(small.scale, 1) && NEAR(small.tx, 0) && NEAR(small.ty, 0));
}

static void t_the_picture_covers_the_screen(void) {
    IPDPinch p;
    ipd_pinch_begin(&p, ipd_zoom_identity(), 10, 10, 100);
    IPDZoom z = ipd_pinch_update(&p, 900, 700, 300, W, H); // zoom at a corner, then drag far away
    CHECK(z.tx <= 0 && z.ty <= 0);
    CHECK(z.tx + W * z.scale >= W - 0.01f && z.ty + H * z.scale >= H - 0.01f);
    ipd_pinch_begin(&p, z, 900, 700, 300);
    IPDZoom back = ipd_pinch_update(&p, 900, 700, 100, W, H); // spread back to where it started
    CHECK(NEAR(back.scale, 1) && NEAR(back.tx, 0) && NEAR(back.ty, 0));
}

static void t_keeps_the_last_place(void) {
    // zoom, pan, lift; a second pinch starts from there and goes on from there
    IPDPinch p;
    ipd_pinch_begin(&p, ipd_zoom_identity(), 400, 300, 100);
    IPDZoom z = ipd_pinch_update(&p, 380, 290, 200, W, H);
    ipd_pinch_begin(&p, z, 500, 400, 150);
    IPDZoom z2 = ipd_pinch_update(&p, 500, 400, 150, W, H);
    CHECK(NEAR(z2.scale, z.scale) && NEAR(z2.tx, z.tx) && NEAR(z2.ty, z.ty));
}

static void t_no_spread(void) {
    IPDPinch p;
    ipd_pinch_begin(&p, ipd_zoom_identity(), 10, 10, 0); // fingers on one spot: no division by zero
    IPDZoom z = ipd_pinch_update(&p, 10, 10, 50, W, H);
    CHECK(isfinite(z.scale) && isfinite(z.tx) && isfinite(z.ty));
}

int main(void) {
    t_no_change();
    t_zooms_at_the_fingers();
    t_pans_while_the_fingers_stay();
    t_limits();
    t_the_picture_covers_the_screen();
    t_no_spread();
    t_keeps_the_last_place();
    if (failures) { printf("%d check(s) failed\n", failures); return 1; }
    printf("zoom: all passed\n");
    return 0;
}
