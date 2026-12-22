// Pointer input over UDP (network sessions) — see "UDP input" in PROTOCOL.md. Pure C, tested on the
// Mac (client/tests/test_input.c).
//
// Moves go as datagrams: a lost one is replaced by the next. Presses and releases are numbered; every
// datagram repeats the last few, and they also go over TCP, so the host applies each exactly once.
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define IPD_UP_INPUT 0x21 // datagram kinds, client → host
#define IPD_UP_SHOWN 0x22
#define IPD_UP_NACK 0x23
#define IPD_UP_SHOWN_AT 0x24 // u32 frame id · u32 client ms (hosts that set INPUT_UDP flags bit 0)
#define IPD_UP_PROBE 0x25    // empty: proves the way up as UDP starts, until INPUT_UDP comes
#define IPD_PRESSES_KEPT 4
// largest INPUT body: kind · u16 x · u16 y · u32 ms · u8 n · n × 8
#define IPD_INPUT_BODY_MAX (1 + 9 + 8 * IPD_PRESSES_KEPT)

typedef struct {
    uint16_t number;
    uint8_t action; // 1 down, 2 up
    uint8_t button; // 0 left, 1 right, 2 middle
    uint16_t x, y;
} IPDPress;

typedef struct {
    IPDPress kept[IPD_PRESSES_KEPT]; // oldest first
    int count;
    uint16_t next; // number of the next press
} IPDPresses;

// Records a press (action 1) or release (2) and returns its number.
uint16_t ipd_presses_add(IPDPresses *p, uint8_t action, uint8_t button, uint16_t x, uint16_t y);
// Forgets the kept presses (a new session); numbering goes on.
void ipd_presses_clear(IPDPresses *p);
// Two-finger scroll acceleration by the fingers' speed (pt/s, either sign): 1 up to 200 pt/s, so a slow move
// is exact (a line in Terminal); rising evenly to 3 at 1600 pt/s, as a trackpad accelerates a flick.
float ipd_scroll_gain(float speed);

// Trackpad pointer acceleration, shaped like a Mac's: the gain rises smoothly from its value at rest (slow
// moves stay exact) to a cap for fast ones, with no step between. speed: the finger's smoothed speed in view
// points per second (either sign); tracking: the menu's pointer speed, 0 slowest … 1 fastest (clamped).
float ipd_pointer_gain(float speed, float tracking);

// The finger's speed for ipd_pointer_gain, smoothed over ~80 ms so one uneven touch sample does not jump the
// gain. After a pause (or a reset) a move starts from rest: the gain at rest, exact aiming.
typedef struct {
    double t;    // when the last sample came (seconds)
    float speed; // points per second
    int valid;
} IPDPointerSpeed;
void ipd_pointer_speed_reset(IPDPointerSpeed *s);
// A move by dx, dy (view points) at time t (seconds): returns the smoothed speed.
float ipd_pointer_speed_step(IPDPointerSpeed *s, double t, float dx, float dy);
// Writes an INPUT body (kind byte first) with the position, the send time and the kept presses.
size_t ipd_input_body(const IPDPresses *p, uint16_t x, uint16_t y, uint32_t ms, uint8_t out[IPD_INPUT_BODY_MAX]);

// Trackpad taps: a tap presses at once and releases a moment later (IPD_TAP_HOLD). A finger that lands in
// between and moves drags with that same press (selects text, moves a window: one press, so by letters and not
// by words); one that lifts again makes a double click. Each call says what to send.
#define IPD_TAP_HOLD 0.2 // s
typedef enum { IPDTapNothing, IPDTapDown, IPDTapUp, IPDTapUpDown } IPDTapSend;
typedef struct { bool held; } IPDTapDrag;
IPDTapSend ipd_tap_tapped(IPDTapDrag *t);  // a finger tapped: wait IPD_TAP_HOLD, then ipd_tap_release
bool ipd_tap_drag(IPDTapDrag *t);          // the finger moved or stayed: true: the press is already there, the drag takes it over
IPDTapSend ipd_tap_release(IPDTapDrag *t); // the wait is over, or another gesture began
