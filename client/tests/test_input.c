// Tests for the UDP input packer: make -C client test
#include "IPDInput.h"
#include <stdio.h>
#include <string.h>

static int failures;
#define CHECK(c) do { if (!(c)) { printf("FAIL  %s:%d  %s\n", __FILE__, __LINE__, #c); failures++; } } while (0)

// The same bytes are checked by the host (host/src/input.rs, test client_layout): the two must agree.
static void t_layout(void) {
    IPDPresses p = {0};
    p.next = 7;
    CHECK(ipd_presses_add(&p, 1, 1, 0x0102, 0x0304) == 7);
    uint8_t b[IPD_INPUT_BODY_MAX];
    size_t n = ipd_input_body(&p, 0xFFFF, 0x8000, 0x01020304, b);
    const uint8_t want[] = {0x21, 0xFF, 0xFF, 0x80, 0x00, 0x01, 0x02, 0x03, 0x04, 1, 0x00, 0x07, 1, 1, 0x01, 0x02, 0x03, 0x04};
    CHECK(n == sizeof want);
    CHECK(memcmp(b, want, sizeof want) == 0);
    printf("ok    layout\n");
}

static void t_keeps_the_last_four_oldest_first(void) {
    IPDPresses p = {0};
    for (int i = 0; i < 6; i++) ipd_presses_add(&p, (uint8_t)(1 + i % 2), 0, (uint16_t)i, 0);
    CHECK(p.count == 4);
    for (int i = 0; i < 4; i++) CHECK(p.kept[i].number == i + 2 && p.kept[i].x == i + 2);
    uint8_t b[IPD_INPUT_BODY_MAX];
    CHECK(ipd_input_body(&p, 0, 0, 0, b) == IPD_INPUT_BODY_MAX);
    printf("ok    keeps_the_last_four_oldest_first\n");
}

static void t_numbers_wrap(void) {
    IPDPresses p = {0};
    p.next = 65535;
    CHECK(ipd_presses_add(&p, 1, 0, 0, 0) == 65535);
    CHECK(ipd_presses_add(&p, 2, 0, 0, 0) == 0);
    printf("ok    numbers_wrap\n");
}

static void t_no_presses(void) {
    IPDPresses p = {0};
    uint8_t b[IPD_INPUT_BODY_MAX];
    CHECK(ipd_input_body(&p, 1, 2, 3, b) == 10);
    CHECK(b[9] == 0);
    printf("ok    no_presses\n");
}

// A new session starts with no presses to repeat: the host's merge of a new session applies whatever the
// first datagram carries, so the last session's clicks would land again at their old positions.
static void t_cleared_for_a_new_session(void) {
    IPDPresses p = {0};
    ipd_presses_add(&p, 1, 0, 100, 100);
    ipd_presses_add(&p, 2, 0, 100, 100);
    ipd_presses_clear(&p);
    uint8_t b[IPD_INPUT_BODY_MAX];
    CHECK(ipd_input_body(&p, 1, 2, 3, b) == 10);
    CHECK(b[9] == 0);
    CHECK(ipd_presses_add(&p, 1, 0, 5, 5) == 2); // numbers go on: no harm, and one less thing to reason about
}

static void t_scroll_gain(void) {
    CHECK(ipd_scroll_gain(0) == 1.0f);
    CHECK(ipd_scroll_gain(200) == 1.0f);    // slow: exactly what the fingers did (a line in Terminal)
    CHECK(ipd_scroll_gain(1600) == 3.0f);   // a fast flick: like a trackpad's acceleration
    CHECK(ipd_scroll_gain(5000) == 3.0f);   // capped
    CHECK(ipd_scroll_gain(-900) == ipd_scroll_gain(900)); // either way
    float prev = 1;
    for (int v = 200; v <= 1600; v += 50) { float g = ipd_scroll_gain(v); CHECK(g >= prev); CHECK(g - prev < 0.15f); prev = g; }
}

int main(void) {
    t_layout();
    t_keeps_the_last_four_oldest_first();
    t_numbers_wrap();
    t_no_presses();
    t_cleared_for_a_new_session();
    t_scroll_gain();
    if (failures) { printf("%d check(s) failed\n", failures); return 1; }
    printf("input: all passed\n");
    return 0;
}
