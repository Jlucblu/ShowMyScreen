#include "IPDCharKeys.h"
#include <stddef.h>

// the ЙЦУКЕН letters, in the order of the US keys they sit on
static const uint16_t kRu[] = {0x0439, 0x0446, 0x0443, 0x043A, 0x0435, 0x043D, 0x0433, 0x0448, 0x0449, 0x0437, 0x0445, 0x044A, 0x0444, 0x044B, 0x0432, 0x0430, 0x043F, 0x0440, 0x043E, 0x043B, 0x0434, 0x0436, 0x044D, 0x044F, 0x0447, 0x0441, 0x043C, 0x0438, 0x0442, 0x044C, 0x0431, 0x044E, 0x0451};
static const char kUs[] = "qwertyuiop[]asdfghjkl;'zxcvbnm,.`";

// the shifted symbols of a US keyboard and their keys: Cmd+? or Cmd+Shift+= work like on a real keyboard
static const char kShifted[] = "!@#$%^&*()_+{}|:\"~<>?";
static const uint16_t kShiftedKey[] = {0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27,
                                       0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38};

static uint16_t usKey(uint16_t c, uint8_t *shift) {
    *shift = 0;
    if (c >= 'a' && c <= 'z') return 0x04 + (c - 'a');
    if (c >= 'A' && c <= 'Z') { *shift = 1; return 0x04 + (c - 'A'); }
    if (c >= '1' && c <= '9') return 0x1E + (c - '1');
    if (c == '0') return 0x27;
    switch (c) {
        case ' ': return 0x2C;
        case '-': return 0x2D; case '=': return 0x2E; case '[': return 0x2F; case ']': return 0x30;
        case '\\': return 0x31; case ';': return 0x33; case '\'': return 0x34; case '`': return 0x35;
        case ',': return 0x36; case '.': return 0x37; case '/': return 0x38;
    }
    for (size_t i = 0; i < sizeof kShiftedKey / sizeof kShiftedKey[0]; i++)
        if (c == (uint8_t)kShifted[i]) { *shift = 1; return kShiftedKey[i]; }
    return 0;
}

uint16_t ipd_hid_for_char(uint16_t c, uint8_t *shift) {
    uint16_t hid = usKey(c, shift);
    if (hid) return hid;
    // Cyrillic capitals: А-Я are a-я minus 0x20, Ё is ё minus 0x50
    uint16_t lower = c >= 0x0410 && c <= 0x042F ? (uint16_t)(c + 0x20) : c == 0x0401 ? 0x0451 : c;
    for (size_t i = 0; i < sizeof kRu / sizeof kRu[0]; i++) {
        if (kRu[i] != lower) continue;
        uint8_t ignored;
        hid = usKey((uint8_t)kUs[i], &ignored);
        *shift = lower != c;
        return hid;
    }
    *shift = 0;
    return 0;
}
