#include "IPDAddress.h"
#include <arpa/inet.h>
#include <string.h>

// The text without the spaces around it; false: empty or too long.
static bool trimmed(const char *s, char *out, size_t cap) {
    if (!s) return false;
    s += strspn(s, " \t\r\n");
    size_t n = strlen(s);
    while (n && strchr(" \t\r\n", s[n - 1])) n--;
    if (!n || n >= cap) return false;
    memcpy(out, s, n);
    out[n] = 0;
    return true;
}

bool ipd_address_parse(const char *ip, const char *port, char out_ip[16], uint16_t *out_port, bool *bad_port) {
    char a[16], p[6];
    struct in_addr in;
    if (bad_port) *bad_port = false;
    if (!trimmed(ip, a, sizeof a) || inet_pton(AF_INET, a, &in) != 1) return false;
    uint32_t top = ntohl(in.s_addr) >> 24;
    if (top == 0 || top >= 224) return false;
    if (bad_port) *bad_port = true;
    if (!trimmed(port, p, sizeof p)) return false;
    uint32_t n = 0;
    for (const char *c = p; *c; c++) {
        if (*c < '0' || *c > '9') return false;
        n = n * 10 + (uint32_t)(*c - '0');
    }
    if (n < 1 || n > 65535) return false;
    if (bad_port) *bad_port = false;
    strcpy(out_ip, a);
    *out_port = (uint16_t)n;
    return true;
}
