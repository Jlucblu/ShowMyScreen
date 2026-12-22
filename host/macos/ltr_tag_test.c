// Test for ipd_ltr.h: cc -std=c11 -Wall host/macos/ltr_tag_test.c -o /tmp/t && /tmp/t
#include "ipd_ltr.h"
#include <stdio.h>

static int failed;
#define CHECK(c) do { if (!(c)) { printf("FAIL  %s:%d %s\n", __FILE__, __LINE__, #c); failed = 1; } } while (0)

int main(void) {
    int64_t tok;
    // a token of the current encoder comes back as it was
    CHECK(ipd_ltr_untag(ipd_ltr_tag(3, 41), 3, &tok) && tok == 41);
    // the same number from the encoder before a resize is not this encoder's: ignored
    CHECK(!ipd_ltr_untag(ipd_ltr_tag(2, 41), 3, &tok));
    // no token stays no token
    CHECK(ipd_ltr_tag(3, -1) == -1);
    CHECK(!ipd_ltr_untag(-1, 3, &tok));
    // the generation wraps without colliding with the one before
    CHECK(!ipd_ltr_untag(ipd_ltr_tag(IPD_LTR_GEN_MASK, 7), 0, &tok));
    CHECK(ipd_ltr_untag(ipd_ltr_tag(IPD_LTR_GEN_MASK + 1, 7), 0, &tok) && tok == 7);
    if (!failed) printf("ltr tags: all passed\n");
    return failed;
}
