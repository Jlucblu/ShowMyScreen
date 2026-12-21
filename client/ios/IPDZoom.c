#include "IPDZoom.h"

IPDZoom ipd_zoom_identity(void) { return (IPDZoom){1, 0, 0}; }

bool ipd_zoom_zoomed(IPDZoom z) { return z.scale > 1.001f; }

void ipd_pinch_begin(IPDPinch *p, IPDZoom from, float sx, float sy, float spread) {
    p->from = from;
    p->sx = sx;
    p->sy = sy;
    p->spread = spread;
}

static float clampf(float v, float lo, float hi) { return v < lo ? lo : v > hi ? hi : v; }

IPDZoom ipd_pinch_update(const IPDPinch *p, float sx, float sy, float spread, float w, float h) {
    float k = p->spread > 1 && spread > 0 ? spread / p->spread : 1;
    IPDZoom z;
    z.scale = clampf(p->from.scale * k, 1, IPD_ZOOM_MAX);
    // the picture point that was under the fingers when the pinch started
    float qx = (p->sx - p->from.tx) / p->from.scale, qy = (p->sy - p->from.ty) / p->from.scale;
    z.tx = clampf(sx - z.scale * qx, w * (1 - z.scale), 0);
    z.ty = clampf(sy - z.scale * qy, h * (1 - z.scale), 0);
    return z;
}
