#include "IPDPower.h"

bool ipd_power_charges(IPDPowerWatch *w, IPDPowerNow n) {
    if (!n.plugged || !w->plugged) { // a new cable, or none: nothing known about it yet
        *w = (IPDPowerWatch){n.plugged, n.level, false};
    } else if (n.level >= 0) {
        if (w->level >= 0 && n.level < w->level - 0.001) w->falling = true;
        else if (w->level >= 0 && n.level > w->level + 0.001) w->falling = false;
        w->level = n.level;
    }
    if (!n.charging) return false;
    if (n.capable >= 0) return n.capable > 0;
    return !w->falling;
}
