// DMA-BUF frames → memory (linux_gl.c).
#pragma once
#include <stdint.h>

#define IPD_FOURCC_XR24 0x34325258u // DRM_FORMAT_XRGB8888: bytes B G R x
#define IPD_FOURCC_AR24 0x34325241u // DRM_FORMAT_ARGB8888: bytes B G R A

// The layouts (DRM modifiers) of this format that ipd_gl_read takes; 0: no import on this machine.
int ipd_gl_modifiers(uint32_t fourcc, uint64_t *out, int max);
// Copies a w x h frame to dst (BGRx, no padding). 0 on failure.
int ipd_gl_read(int fd, uint32_t fourcc, uint64_t modifier, int offset, int stride, int w, int h, uint8_t *dst);
