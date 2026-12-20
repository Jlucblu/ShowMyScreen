// The key a character sits on, for shortcuts typed with a modifier from the keyboard bar. Pure C, tested
// on the Mac (client/tests/test_charkeys.c).
#pragma once
#include <stdint.h>

// A UTF-16 character → the HID usage (page 7) of its key on a US keyboard, *shift set when it needs Shift.
// Russian ЙЦУКЕН letters map to the same keys (Cmd + «с» is Cmd+C). 0: no key for it.
uint16_t ipd_hid_for_char(uint16_t c, uint8_t *shift);
