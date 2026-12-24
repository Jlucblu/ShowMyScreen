#include "IPDDialTicket.h"

IPDDialTicket ipd_dial_ticket(IPDDialState *s, bool user, unsigned long restartOf) {
    if (user && !restartOf) { s->pick++; s->automatic++; }
    return (IPDDialTicket){user, user ? s->pick : s->automatic, restartOf, s->ends};
}

void ipd_dial_cancel_automatic(IPDDialState *s) { s->automatic++; }
void ipd_dial_cancel(IPDDialState *s) { s->automatic++; s->pick++; }
void ipd_dial_disconnected(IPDDialState *s) { ipd_dial_cancel(s); s->ends++; }

bool ipd_dial_wanted(const IPDDialTicket *t, const IPDDialState *s, unsigned long session, bool running) {
    if (t->ends != s->ends) return false;
    if (t->restartOf) return t->restartOf == session;
    return t->user ? t->number == s->pick : t->number == s->automatic && !running;
}

bool ipd_dial_goes_on(const IPDDialTicket *t, const IPDDialState *s, unsigned long ending, unsigned long session, bool running) {
    if (t->ends != s->ends) return false;
    return session == ending || ipd_dial_wanted(t, s, session, running);
}

bool ipd_arrival_goes_on(unsigned long asked, unsigned long session, bool running, bool upgrade) {
    return !running || session == asked || upgrade;
}
