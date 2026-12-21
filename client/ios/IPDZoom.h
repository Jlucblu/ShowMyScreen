// Pinch-to-zoom geometry for the iPad's own picture (a local magnifier: the computer's screen does not
// change). Pure C, tested on the Mac (client/tests/test_zoom.c).
//
// A zoom maps a picture point q to the screen as scale * q + t, in points, with the picture's top left at 0.
#pragma once
#include <stdbool.h>

#define IPD_ZOOM_MAX 4.0f

typedef struct { float scale, tx, ty; } IPDZoom;
typedef struct { IPDZoom from; float sx, sy, spread; } IPDPinch; // where the pinch started

IPDZoom ipd_zoom_identity(void);
bool ipd_zoom_zoomed(IPDZoom z); // anything but 1:1
// The two fingers landed (or the pinch was recognised) at centroid sx, sy with this spread, at zoom from.
void ipd_pinch_begin(IPDPinch *p, IPDZoom from, float sx, float sy, float spread);
// The fingers are now at sx, sy with this spread: the picture point first under them stays under them, the
// scale follows the spread (1 … IPD_ZOOM_MAX), and the picture always covers the w × h screen.
IPDZoom ipd_pinch_update(const IPDPinch *p, float sx, float sy, float spread, float w, float h);
