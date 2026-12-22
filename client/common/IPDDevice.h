// What the client says about its device in HELLO. Pure C, tested on the Mac (client/tests/test_device.c).
#pragma once
#include <stdint.h>

// The highest H.264 level (x 10) the hardware decodes, by the system's name for the model (hw.machine).
// iPad 2, iPad mini and iPad 3 (A5, A5X): 4.1, as Apple states, not measured here. iPad 4 (A6X): 4.2, measured.
// Others: 4.2.
uint8_t ipd_decoder_level(const char *machine);
