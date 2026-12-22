// The decoder's limit by model (common/IPDDevice.c).
#include "IPDDevice.h"
#include <stdio.h>

static int failures;
#define CHECK(c) do { if (!(c)) { printf("FAIL  %s:%d  %s\n", __FILE__, __LINE__, #c); failures++; } } while (0)

int main(void) {
    CHECK(ipd_decoder_level("iPad2,1") == 41); // iPad 2
    CHECK(ipd_decoder_level("iPad2,5") == 41); // iPad mini
    CHECK(ipd_decoder_level("iPad3,1") == 41); // iPad 3
    CHECK(ipd_decoder_level("iPad3,3") == 41);
    CHECK(ipd_decoder_level("iPad3,4") == 42); // iPad 4
    CHECK(ipd_decoder_level("iPad3,6") == 42);
    CHECK(ipd_decoder_level("iPad4,1") == 42); // iPad Air
    CHECK(ipd_decoder_level("iPad13,4") == 42);
    CHECK(ipd_decoder_level("arm64") == 42);
    CHECK(ipd_decoder_level("") == 42);
    if (!failures) printf("device: ok\n");
    return failures != 0;
}
