// When the overlay shows the bolt (ios/IPDPower.c).
#include "IPDPower.h"
#include <stdio.h>

static int failures;
#define CHECK(c) do { if (!(c)) { printf("FAIL  %s:%d  %s\n", __FILE__, __LINE__, #c); failures++; } } while (0)

static bool look(IPDPowerWatch *w, bool plugged, bool charging, int capable, double level) {
    return ipd_power_charges(w, (IPDPowerNow){plugged, charging, capable, level});
}

int main(void) {
    IPDPowerWatch w = {0};
    // the system's word decides: a weak port (0.5 A) is not charging, whatever UIDevice says
    CHECK(!look(&w, true, true, 0, 0.50));
    CHECK(look(&w, true, true, 1, 0.50));
    CHECK(look(&w, true, true, 1, 0.49)); // capable, and the level dips under load: still a charger
    CHECK(!look(&w, false, false, 0, 0.49));
    CHECK(!look(&w, true, false, 1, 1.0)); // full

    // not known: by the level, once it falls on the cable
    w = (IPDPowerWatch){0};
    CHECK(!look(&w, false, false, -1, 0.60));
    CHECK(look(&w, true, true, -1, 0.59)); // fell before the cable came: says nothing about it
    CHECK(look(&w, true, true, -1, 0.59));
    CHECK(!look(&w, true, true, -1, 0.58));
    CHECK(!look(&w, true, true, -1, 0.58));
    CHECK(look(&w, true, true, -1, 0.59)); // rises again
    CHECK(!look(&w, true, true, -1, 0.58));
    CHECK(!look(&w, false, false, -1, 0.57));
    CHECK(look(&w, true, true, -1, 0.57)); // another cable
    CHECK(look(&w, true, true, -1, -1)); // level unknown
    if (!failures) printf("power: all passed\n");
    return failures != 0;
}
