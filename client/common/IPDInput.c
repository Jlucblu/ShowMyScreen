#include "IPDInput.h"
#include <math.h>
#include "IPDBytes.h"
#include <string.h>

uint16_t ipd_presses_add(IPDPresses *p, uint8_t action, uint8_t button, uint16_t x, uint16_t y) {
    if (p->count == IPD_PRESSES_KEPT) {
        memmove(p->kept, p->kept + 1, sizeof p->kept[0] * (IPD_PRESSES_KEPT - 1));
        p->count--;
    }
    uint16_t n = p->next++;
    p->kept[p->count++] = (IPDPress){n, action, button, x, y};
    return n;
}

void ipd_presses_clear(IPDPresses *p) {
    memset(p->kept, 0, sizeof p->kept);
    p->count = 0;
}

size_t ipd_input_body(const IPDPresses *p, uint16_t x, uint16_t y, uint32_t ms, uint8_t out[IPD_INPUT_BODY_MAX]) {
    out[0] = IPD_UP_INPUT;
    wr16(out + 1, x);
    wr16(out + 3, y);
    wr32(out + 5, ms);
    out[9] = (uint8_t)p->count;
    uint8_t *t = out + 10;
    for (int i = 0; i < p->count; i++, t += 8) {
        const IPDPress *k = &p->kept[i];
        wr16(t, k->number);
        t[2] = k->action;
        t[3] = k->button;
        wr16(t + 4, k->x);
        wr16(t + 6, k->y);
    }
    return (size_t)(t - out);
}

float ipd_scroll_gain(float speed) {
    const float slow = 200, fast = 1600, top = 3;
    if (speed < 0) speed = -speed;
    if (speed <= slow) return 1;
    if (speed >= fast) return top;
    return 1 + (top - 1) * (speed - slow) / (fast - slow);
}

// gain = rest + (cap - rest) · x² / (1 + x²), x = speed / 700 pt/s: flat at rest (zero slope, so slow moves
// stay exact), half-way at 700 pt/s, near the cap past ~2000. The slider moves both ends: at rest 0.6 … 1.4
// (1.0, 1:1, in the middle), the cap 1.6 … 4.0.
float ipd_pointer_gain(float speed, float tracking) {
    const float mid = 700;
    if (tracking < 0) tracking = 0;
    if (tracking > 1) tracking = 1;
    float rest = 0.6f + 0.8f * tracking, cap = 1.6f + 2.4f * tracking;
    float x = fabsf(speed) / mid, x2 = x * x;
    return rest + (cap - rest) * x2 / (1 + x2);
}

void ipd_pointer_speed_reset(IPDPointerSpeed *s) {
    s->t = 0;
    s->speed = 0;
    s->valid = 0;
}

float ipd_pointer_speed_step(IPDPointerSpeed *s, double t, float dx, float dy) {
    const double tau = 0.08, pause = 0.1; // smoothing time; a gap this long is a rest
    double dt = t - s->t;
    if (!s->valid || dt > pause || dt <= 0) {
        s->valid = 1;
        s->t = t;
        s->speed = 0;
        return 0;
    }
    if (dt < 0.001) dt = 0.001;
    float now = sqrtf(dx * dx + dy * dy) / (float)dt;
    float a = (float)(1 - exp(-dt / tau));
    s->speed += a * (now - s->speed);
    s->t = t;
    return s->speed;
}

IPDTapSend ipd_tap_tapped(IPDTapDrag *t) {
    if (t->held) return IPDTapUpDown;
    t->held = true;
    return IPDTapDown;
}

bool ipd_tap_drag(IPDTapDrag *t) {
    bool had = t->held;
    t->held = false;
    return had;
}

IPDTapSend ipd_tap_release(IPDTapDrag *t) {
    return ipd_tap_drag(t) ? IPDTapUp : IPDTapNothing;
}
