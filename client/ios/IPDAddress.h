// A computer's address typed by hand.
#pragma once
#include <stdbool.h>
#include <stdint.h>
// An IPv4 address of a computer (four decimal parts; not 0.0.0.0, broadcast or multicast) and a port 1–65535.
// Spaces around either are ignored. False leaves the outputs alone. bad_port tells which of the two is wrong.
bool ipd_address_parse(const char *ip, const char *port, char out_ip[16], uint16_t *out_port, bool *bad_port);
// Whether what was typed is this pairing code: the same digits, whatever spaces are in either.
bool ipd_code_matches(const char *typed, const char *code);

// While an address is being typed at its end: only digits and dots stay, and the dot after a part that cannot grow
// (three digits, 26 and up, 0) comes by itself. A digit that would make a part over 255 starts the next one.
void ipd_address_mask(const char *typed, char out[16]);
// Whether the text can still become an address: up to four parts, each empty or 0–255.
bool ipd_address_draft(const char *text);
// What is still to be typed, as zeros ("192." → "000.000.000"); empty if the text is no such draft.
void ipd_address_rest(const char *text, char out[16]);
// Whether the text can be a port as it is typed: empty, or 1–65535 without a leading zero.
bool ipd_port_draft(const char *text);
// The code's digits as the computer shows them, "244 551"; returns what is still to be typed ("244 5" → "00").
const char *ipd_code_mask(const char *typed, char out[8]);
