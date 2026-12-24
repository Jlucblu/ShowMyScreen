// Tests for the computer's answer that comes while the iPad still asks for the code: make -C client test
#include "IPDEarlyReply.h"
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

static int failed;
#define CHECK(c) do { if (!(c)) { printf("FAIL  %s:%d %s\n", __FILE__, __LINE__, #c); failed = 1; } } while (0)

static void t_an_answer_is_taken_once_and_whole(void) {
    int s[2];
    char buf[4] = {0};
    CHECK(socketpair(AF_UNIX, SOCK_STREAM, 0, s) == 0);
    CHECK(ipd_early_reply(s[0], buf, 4) == IPDReplyNone); // and does not wait
    CHECK(write(s[1], "ab", 2) == 2);
    CHECK(ipd_early_reply(s[0], buf, 4) == IPDReplyNone); // a part stays for later
    CHECK(write(s[1], "cdef", 4) == 4);
    CHECK(ipd_early_reply(s[0], NULL, 0) == IPDReplyNone); // reads nothing
    CHECK(ipd_early_reply(s[0], buf, 4) == IPDReplyHere && memcmp(buf, "abcd", 4) == 0);
    CHECK(read(s[0], buf, 4) == 2 && memcmp(buf, "ef", 2) == 0); // what follows is left alone
    close(s[0]); close(s[1]);
}

static void t_a_closed_connection_is_noticed(void) {
    for (int look = 0; look < 2; look++) {
        int s[2];
        char buf[4];
        CHECK(socketpair(AF_UNIX, SOCK_STREAM, 0, s) == 0);
        close(s[1]);
        CHECK(ipd_early_reply(s[0], look ? NULL : buf, 4) == IPDReplyGone);
        close(s[0]);
    }
}

static void t_an_answer_before_the_end_still_counts(void) {
    int s[2];
    char buf[4];
    CHECK(socketpair(AF_UNIX, SOCK_STREAM, 0, s) == 0);
    CHECK(write(s[1], "abcd", 4) == 4);
    close(s[1]);
    CHECK(ipd_early_reply(s[0], buf, 4) == IPDReplyHere);
    CHECK(ipd_early_reply(s[0], NULL, 0) == IPDReplyGone);
    close(s[0]);
}

int main(void) {
    t_an_answer_is_taken_once_and_whole();
    t_a_closed_connection_is_noticed();
    t_an_answer_before_the_end_still_counts();
    printf(failed ? "earlyreply: FAILED\n" : "earlyreply: all passed\n");
    return failed;
}
