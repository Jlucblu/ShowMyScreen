#include "IPDDevice.h"
#include <stdio.h>

uint8_t ipd_decoder_level(const char *machine) {
    int gen, sub;
    if (sscanf(machine, "iPad%d,%d", &gen, &sub) == 2 && (gen == 2 || (gen == 3 && sub <= 3))) return 41;
    return 42;
}
