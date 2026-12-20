// The key a character sits on, for shortcuts from the keyboard bar (ios/IPDCharKeys.c).
#include "IPDCharKeys.h"
#include <stdio.h>

static int failures;
#define CHECK(c) do { if (!(c)) { printf("FAIL  %s:%d  %s\n", __FILE__, __LINE__, #c); failures++; } } while (0)

static int is(uint16_t c, uint16_t hid, uint8_t shift) {
    uint8_t s = 9;
    return ipd_hid_for_char(c, &s) == hid && s == shift;
}

int main(void) {
    CHECK(is('a', 0x04, 0));
    CHECK(is('Z', 0x1D, 1));
    CHECK(is('1', 0x1E, 0));
    CHECK(is('0', 0x27, 0));
    CHECK(is(' ', 0x2C, 0));
    CHECK(is('/', 0x38, 0));
    // shifted symbols of a US keyboard: their key with Shift (Cmd+? is Cmd+Shift+/)
    CHECK(is('?', 0x38, 1));
    CHECK(is('+', 0x2E, 1));
    CHECK(is('!', 0x1E, 1));
    CHECK(is(')', 0x27, 1));
    CHECK(is('"', 0x34, 1));
    CHECK(is('~', 0x35, 1));
    CHECK(is('<', 0x36, 1));
    // Russian ЙЦУКЕН letters: the same keys (Cmd + «с» is Cmd+C), capitals with Shift
    CHECK(is(0x0441, 0x06, 0)); // с
    CHECK(is(0x0421, 0x06, 1)); // С
    CHECK(is(0x0439, 0x14, 0)); // й → q
    CHECK(is(0x0451, 0x35, 0)); // ё → `
    CHECK(is(0x0401, 0x35, 1)); // Ё
    CHECK(is(0x0445, 0x2F, 0)); // х → [
    // no key for it
    CHECK(is(0x00E9, 0, 0)); // é
    CHECK(is(0x20AC, 0, 0)); // €
    if (failures) { printf("%d check(s) failed\n", failures); return 1; }
    printf("charkeys: all passed\n");
    return 0;
}
