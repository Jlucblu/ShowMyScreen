// The floating panel's geometry (ui-sketches/002, 004): a capsule centred on one side of the screen, 12 pt
// from the edge, along that edge (across it at the left and right). Pure C, tested on the Mac
// (client/tests/test_panel.c).
#pragma once

#include <stdbool.h>

#define IPD_PANEL_THICK 64   // pt across the panel
#define IPD_PANEL_BUTTON 55  // pt per button along it (plus 8 pt at each end)
#define IPD_PANEL_MARGIN 12  // pt from the screen's edges

enum { IPD_SIDE_NEAREST = -1, IPD_SIDE_TOP = 0, IPD_SIDE_RIGHT = 1, IPD_SIDE_BOTTOM = 2, IPD_SIDE_LEFT = 3 };

typedef struct { float x, y, w, h; } IPDPanelFrame;

// The next step of the bitrate cap after `now` (steps: lowest first, n > 0); from the highest back to the lowest.
int ipd_rate_next(int now, const int *steps, int n);

#define IPD_RATE_AUTO 255 // the cap follows the link (STREAM_RATE)
// What a tap on the button asks for: the steps in turn, then automatic, then the lowest again. automatic: 1 on,
// 0 off, -1 the host has no such mode.
int ipd_rate_tap(int now, int automatic, const int *steps, int n);
// What a new session asks the host for, 0: nothing, its own cap stays. shared: the user chose automatic, on
// whichever link; it goes for both. Otherwise (or if the host has no such mode, automatic -1) the step chosen for
// this link, 0: none.
int ipd_rate_want(bool shared, int automatic, int own, int now, const int *steps, int n);

// The side whose edge is closest to x, y on a w × h screen (a tie: top, right, bottom, left in that order).
int ipd_panel_nearest_side(float x, float y, float w, float h);
// The side to show the panel at: the one chosen in the menu, or (IPD_SIDE_NEAREST, or anything unknown)
// the edge nearest to where the fingers held.
int ipd_panel_side(int chosen, float x, float y, float w, float h);
// The panel with this many buttons at a side, kept within the margin.
IPDPanelFrame ipd_panel_frame(int side, int buttons, float w, float h);
