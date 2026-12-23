// A computer's address typed by hand.
#pragma once
#include <stdbool.h>
#include <stdint.h>
// An IPv4 address of a computer (four decimal parts; not 0.0.0.0, broadcast or multicast) and a port 1–65535.
// Spaces around either are ignored. False leaves the outputs alone. bad_port tells which of the two is wrong.
bool ipd_address_parse(const char *ip, const char *port, char out_ip[16], uint16_t *out_port, bool *bad_port);
