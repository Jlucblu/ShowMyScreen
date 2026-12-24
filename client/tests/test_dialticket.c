// Tests for which dial may start a session: make -C client test
#include "IPDDialTicket.h"
#include <stdio.h>

static int failed;
#define CHECK(c) do { if (!(c)) { printf("FAIL  %s:%d %s\n", __FILE__, __LINE__, #c); failed = 1; } } while (0)

static void t_a_pick_voids_the_dials_before_it(void) {
    IPDDialState s = {0};
    IPDDialTicket back = ipd_dial_ticket(&s, false, 0), a = ipd_dial_ticket(&s, true, 0);
    CHECK(!ipd_dial_wanted(&back, &s, 0, false));
    CHECK(ipd_dial_wanted(&a, &s, 0, false));
    IPDDialTicket b = ipd_dial_ticket(&s, true, 0);
    CHECK(!ipd_dial_wanted(&a, &s, 0, false));
    CHECK(ipd_dial_wanted(&b, &s, 3, true)); // over a running session too
    ipd_dial_cancel(&s);
    CHECK(!ipd_dial_wanted(&b, &s, 3, true));
}

static void t_an_automatic_return_never_replaces_a_session(void) {
    IPDDialState s = {0};
    IPDDialTicket t = ipd_dial_ticket(&s, false, 0);
    CHECK(ipd_dial_wanted(&t, &s, 1, false));
    CHECK(!ipd_dial_wanted(&t, &s, 2, true));
    ipd_dial_cancel_automatic(&s);
    CHECK(!ipd_dial_wanted(&t, &s, 1, false));
}

static void t_a_restart_belongs_to_its_session(void) {
    IPDDialState s = {0};
    IPDDialTicket pick = ipd_dial_ticket(&s, true, 0), again = ipd_dial_ticket(&s, true, 5);
    CHECK(ipd_dial_wanted(&pick, &s, 5, true)); // a restart is not a pick
    CHECK(ipd_dial_wanted(&again, &s, 5, true) && ipd_dial_wanted(&again, &s, 5, false));
    CHECK(!ipd_dial_wanted(&again, &s, 6, true));
}

static void t_a_disconnect_voids_everything(void) {
    IPDDialState s = {0};
    IPDDialTicket back = ipd_dial_ticket(&s, false, 0), again = ipd_dial_ticket(&s, true, 5), pick = ipd_dial_ticket(&s, true, 0);
    ipd_dial_disconnected(&s);
    CHECK(!ipd_dial_wanted(&back, &s, 5, false));
    CHECK(!ipd_dial_wanted(&again, &s, 5, false));
    CHECK(!ipd_dial_wanted(&pick, &s, 5, false));
    CHECK(!ipd_dial_goes_on(&pick, &s, 5, 5, false)); // also one already waiting for the session to end
    pick = ipd_dial_ticket(&s, true, 0);
    CHECK(ipd_dial_wanted(&pick, &s, 5, false)); // the next pick counts again
}

static void t_waiting_for_the_old_session_to_end(void) {
    IPDDialState s = {0};
    IPDDialTicket a = ipd_dial_ticket(&s, true, 0);
    CHECK(ipd_dial_goes_on(&a, &s, 5, 5, true));
    IPDDialTicket b = ipd_dial_ticket(&s, true, 0);
    CHECK(ipd_dial_goes_on(&a, &s, 5, 5, false)); // b may still fail: a session is better than none
    CHECK(!ipd_dial_goes_on(&a, &s, 5, 6, true)); // b's session runs: a leaves it alone
    CHECK(!ipd_dial_goes_on(&a, &s, 5, 6, false));
    CHECK(ipd_dial_goes_on(&b, &s, 5, 6, true)); // a was first after all: the latest pick replaces it
}

static void t_an_arrival_replaces_only_what_it_was_allowed_to(void) {
    CHECK(ipd_arrival_goes_on(5, 5, true, false));
    CHECK(ipd_arrival_goes_on(5, 6, false, false)); // whatever came between has ended
    CHECK(!ipd_arrival_goes_on(5, 6, true, false)); // the user picked another one since
    CHECK(ipd_arrival_goes_on(5, 6, true, true));   // the cable of the computer that runs
}

int main(void) {
    t_a_pick_voids_the_dials_before_it();
    t_an_automatic_return_never_replaces_a_session();
    t_a_restart_belongs_to_its_session();
    t_a_disconnect_voids_everything();
    t_waiting_for_the_old_session_to_end();
    t_an_arrival_replaces_only_what_it_was_allowed_to();
    printf(failed ? "dialticket: FAILED\n" : "dialticket: all passed\n");
    return failed;
}
