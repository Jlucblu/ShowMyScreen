// Whether the iPad really charges. UIDevice says "charging" on any cable, also on a port too weak for the iPad
// (0.5 A), where iOS itself writes "Not Charging". The decision is pure C (IPDPower.c, client/tests/test_power.c).
#pragma once
#include <stdbool.h>

typedef struct {
    bool plugged;   // UIDevice: charging or full
    bool charging;  // UIDevice: charging
    int capable;    // the system's ExternalChargeCapable: 1 the source can charge the iPad, 0 it cannot, -1 not known
    double level;   // UIDevice: 0...1, < 0 unknown
} IPDPowerNow;

typedef struct {
    bool plugged;
    double level;   // the last level seen on this cable
    bool falling;   // it went down on the cable and has not risen since
} IPDPowerWatch;

// Call with every look at the battery; true: show the bolt.
bool ipd_power_charges(IPDPowerWatch *w, IPDPowerNow n);

// ExternalChargeCapable from the power driver, -1 when iOS does not let the app read it. For the log: raw,
// if not NULL, gets what the driver said.
int ipd_power_capable(char *raw, int rawLen);
