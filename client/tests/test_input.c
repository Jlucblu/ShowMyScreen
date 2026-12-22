// Tests for the UDP input packer: make -C client test
#include "IPDInput.h"
#include <math.h>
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

// The gain at rest and at the cap for a tracking value (what the curve promises the user).
#define REST(t) (0.6f + 0.8f * (t))
#define CAP(t) (1.6f + 2.4f * (t))

static int near(float a, float b, float tol) { return fabsf(a - b) <= tol; }

static void t_pointer_gain_is_exact_when_slow(void) {
    CHECK(near(ipd_pointer_gain(0, 0.5f), REST(0.5f), 1e-6f));   // at rest: 1:1 by default
    CHECK(near(ipd_pointer_gain(40, 0.5f), REST(0.5f), 0.01f));  // careful aiming: hardly any acceleration
    CHECK(near(ipd_pointer_gain(-40, 0.5f), ipd_pointer_gain(40, 0.5f), 1e-6f)); // either way
    printf("ok    pointer_gain_is_exact_when_slow\n");
}

static void t_pointer_gain_rises_smoothly_to_its_cap(void) {
    float prev = ipd_pointer_gain(0, 0.5f);
    int smooth = 1, rising = 1;
    for (int v = 10; v <= 4000; v += 10) {
        float g = ipd_pointer_gain(v, 0.5f);
        if (g < prev) rising = 0;
        if (g - prev > 0.02f) smooth = 0; // no step anywhere: the change from slow to fast is not felt as a jump
        prev = g;
    }
    CHECK(rising);
    CHECK(smooth);
    CHECK(ipd_pointer_gain(700, 0.5f) > REST(0.5f) + 0.5f); // a brisk move does go further
    CHECK(ipd_pointer_gain(1e6f, 0.5f) <= CAP(0.5f));
    CHECK(ipd_pointer_gain(1e6f, 0.5f) > CAP(0.5f) - 0.01f);
    printf("ok    pointer_gain_rises_smoothly_to_its_cap\n");
}

static void t_pointer_speed_setting_scales_the_curve(void) {
    int ordered = 1;
    for (int v = 0; v <= 3000; v += 100)
        if (!(ipd_pointer_gain(v, 0) < ipd_pointer_gain(v, 0.5f) && ipd_pointer_gain(v, 0.5f) < ipd_pointer_gain(v, 1))) ordered = 0;
    CHECK(ordered);
    CHECK(ipd_pointer_gain(300, -1) == ipd_pointer_gain(300, 0)); // the slider's ends
    CHECK(ipd_pointer_gain(300, 2) == ipd_pointer_gain(300, 1));
    printf("ok    pointer_speed_setting_scales_the_curve\n");
}

static void t_pointer_speed_is_smoothed(void) {
    IPDPointerSpeed s;
    ipd_pointer_speed_reset(&s);
    const double dt = 1.0 / 60; // the iPad 4's touch rate
    CHECK(ipd_pointer_speed_step(&s, 10.0, 5, 0) == 0); // the first move starts from rest
    double t = 10.0;
    float v = 0;
    for (int i = 0; i < 30; i++) { t += dt; v = ipd_pointer_speed_step(&s, t, 3, 4); } // 300 pt/s for 0.5 s
    CHECK(near(v, 300, 15));
    t += dt;
    float spike = ipd_pointer_speed_step(&s, t, 9, 12); // one uneven sample: three times as far
    CHECK(spike > v && spike < v * 1.4f);
    t += 0.2;                                           // the finger rested
    CHECK(ipd_pointer_speed_step(&s, t, 3, 4) == 0);
    ipd_pointer_speed_reset(&s);
    CHECK(ipd_pointer_speed_step(&s, t + dt, 3, 4) == 0);
    printf("ok    pointer_speed_is_smoothed\n");
}

static void t_a_tap_then_a_move_drags(void) {
    IPDTapDrag t = {0};
    CHECK(!ipd_tap_drag(&t)); // a move without a tap before it: no press, the cursor glides
    // a single tap: pressed at once, released after the wait
    CHECK(ipd_tap_tapped(&t) == IPDTapDown && ipd_tap_release(&t) == IPDTapUp);
    CHECK(ipd_tap_release(&t) == IPDTapNothing); // once
    // a tap, then a move: the same press goes on, the drag releases it
    CHECK(ipd_tap_tapped(&t) == IPDTapDown && ipd_tap_drag(&t));
    CHECK(ipd_tap_release(&t) == IPDTapNothing && !ipd_tap_drag(&t));
    // two taps: a double click; a third touch that moves drags with the second press (by words)
    CHECK(ipd_tap_tapped(&t) == IPDTapDown && ipd_tap_tapped(&t) == IPDTapUpDown && ipd_tap_drag(&t));
    CHECK(ipd_tap_tapped(&t) == IPDTapDown && ipd_tap_tapped(&t) == IPDTapUpDown && ipd_tap_release(&t) == IPDTapUp);
    printf("ok    a_tap_then_a_move_drags\n");
}

int main(void) {
    t_layout();
    t_keeps_the_last_four_oldest_first();
    t_numbers_wrap();
    t_no_presses();
    t_cleared_for_a_new_session();
    t_scroll_gain();
    t_pointer_gain_is_exact_when_slow();
    t_pointer_gain_rises_smoothly_to_its_cap();
    t_pointer_speed_setting_scales_the_curve();
    t_pointer_speed_is_smoothed();
    t_a_tap_then_a_move_drags();
    if (failures) { printf("%d check(s) failed\n", failures); return 1; }
    printf("input: all passed\n");
    return 0;
}
