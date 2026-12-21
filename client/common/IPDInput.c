#include "IPDInput.h"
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
