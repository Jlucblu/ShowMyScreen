// Which dial may still start a session. Every dial takes a ticket when it is asked for; a later choice of the user,
// a disconnect or another session voids it, however late its computer answers. Used under the client's lock.
#pragma once
#include <stdbool.h>

typedef struct { unsigned long pick, automatic, ends; } IPDDialState; // zero-initialised
typedef struct { bool user; unsigned long number, restartOf, ends; } IPDDialTicket;

// user: a pick (voids every dial before it), else an automatic return. restartOf: not 0 — neither, it replaces the
// session of that number and voids nothing.
IPDDialTicket ipd_dial_ticket(IPDDialState *s, bool user, unsigned long restartOf);
void ipd_dial_cancel_automatic(IPDDialState *s);
void ipd_dial_cancel(IPDDialState *s);      // picks too: another computer is being picked
void ipd_dial_disconnected(IPDDialState *s); // the user ended the session: nothing under way starts one, restarts neither
// session: the number of the last session started; running: it is still there.
bool ipd_dial_wanted(const IPDDialTicket *t, const IPDDialState *s, unsigned long session, bool running);
// The same while this dial waits for the session `ending` to wind down. It goes on whatever is picked meanwhile (or a
// pick that then fails would leave the iPad with neither), but not over a disconnect or a session started since.
bool ipd_dial_goes_on(const IPDDialTicket *t, const IPDDialState *s, unsigned long ending, unsigned long session, bool running);
// A computer that came by itself (cable or knock) may replace the session it was allowed to, `asked`, or an ended one; a
// cable also any session of its own computer (upgrade).
bool ipd_arrival_goes_on(unsigned long asked, unsigned long session, bool running, bool upgrade);
