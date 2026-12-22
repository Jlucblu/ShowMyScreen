// Long-term reference tokens across encoders. VideoToolbox numbers an encoder's LTR tokens from the
// start, so after an in-place resize the new encoder reuses the old one's numbers: an acknowledgement of
// an old frame arriving late would tell the new encoder that the iPad holds a frame it never got, and the
// next recovery frame would refer to it (seen 2026-12-22: a picture broken into stripes). Tokens leave the
// shim tagged with the encoder's generation; an acknowledgement of another generation is dropped.
// Pure C, tested by host/macos/ltr_tag_test.c.
#pragma once
#include <stdbool.h>
#include <stdint.h>

#define IPD_LTR_GEN_SHIFT 40
#define IPD_LTR_GEN_MASK 0x7FFFFFu // 23 bits: the tagged token stays a positive int64
#define IPD_LTR_TOK_MASK ((INT64_C(1) << IPD_LTR_GEN_SHIFT) - 1)

static inline int64_t ipd_ltr_tag(uint32_t gen, int64_t tok) {
    if (tok < 0) return -1;
    return ((int64_t)(gen & IPD_LTR_GEN_MASK) << IPD_LTR_GEN_SHIFT) | (tok & IPD_LTR_TOK_MASK);
}

static inline bool ipd_ltr_untag(int64_t tagged, uint32_t gen, int64_t *tok) {
    if (tagged < 0 || (uint32_t)(tagged >> IPD_LTR_GEN_SHIFT) != (gen & IPD_LTR_GEN_MASK)) return false;
    *tok = tagged & IPD_LTR_TOK_MASK;
    return true;
}
