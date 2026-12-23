#include "IPDPanel.h"

int ipd_rate_next(int now, const int *steps, int n) {
    for (int i = 0; i < n; i++) if (steps[i] > now) return steps[i];
    return steps[0];
}

int ipd_rate_tap(int now, int automatic, const int *steps, int n) {
    if (automatic == 1) return steps[0];
    if (automatic == 0 && now >= steps[n - 1]) return IPD_RATE_AUTO;
    return ipd_rate_next(now, steps, n);
}

int ipd_rate_want(bool shared, int automatic, int own, int now, const int *steps, int n) {
    if (shared && automatic >= 0) return automatic == 1 ? 0 : IPD_RATE_AUTO;
    for (int i = 0; i < n; i++) if (steps[i] == own) return own == now && automatic != 1 ? 0 : own;
    return 0;
}

int ipd_panel_nearest_side(float x, float y, float w, float h) {
    const float d[4] = {y, w - x, h - y, x};
    int best = 0;
    for (int i = 1; i < 4; i++) if (d[i] < d[best]) best = i;
    return best;
}

int ipd_panel_side(int chosen, float x, float y, float w, float h) {
    if (chosen >= IPD_SIDE_TOP && chosen <= IPD_SIDE_LEFT) return chosen;
    return ipd_panel_nearest_side(x, y, w, h);
}

static float clampf(float v, float lo, float hi) { return v > hi ? hi : v < lo ? lo : v; }

IPDPanelFrame ipd_panel_frame(int side, int buttons, float w, float h) {
    const float m = IPD_PANEL_MARGIN, t = IPD_PANEL_THICK;
    float len = buttons * IPD_PANEL_BUTTON + 16;
    IPDPanelFrame f;
    if (side == IPD_SIDE_RIGHT || side == IPD_SIDE_LEFT) {
        if (len > h - 2 * m) len = h - 2 * m;
        f.w = t; f.h = len;
        f.x = side == IPD_SIDE_LEFT ? m : w - m - t;
        f.y = clampf(h / 2 - len / 2, m, h - m - len);
    } else {
        if (len > w - 2 * m) len = w - 2 * m;
        f.w = len; f.h = t;
        f.y = side == IPD_SIDE_BOTTOM ? h - m - t : m;
        f.x = clampf(w / 2 - len / 2, m, w - m - len);
    }
    return f;
}
