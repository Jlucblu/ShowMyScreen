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

// The next character that is not a space; 0 at the end.
static char next_mark(const char **s) {
    while (**s == ' ') (*s)++;
    return **s ? *(*s)++ : 0;
}

bool ipd_code_matches(const char *typed, const char *code) {
    if (!typed || !code) return false;
    int n = 0;
    for (;;) {
        char a = next_mark(&typed), b = next_mark(&code);
        if (a != b) return false;
        if (!a) return n > 0;
        n++;
    }
}

void ipd_address_mask(const char *typed, char out[16]) {
    int digits = 0, value = 0, dots = 0;
    char *o = out;
    for (const char *c = typed; *c; c++) {
        if (*c >= '0' && *c <= '9') {
            int d = *c - '0';
            if (digits && (!value || value * 10 + d > 255)) { // this part is full
                if (dots == 3) break;
                *o++ = '.';
                dots++;
                digits = value = 0;
            }
            *o++ = *c;
            digits++;
            value = value * 10 + d;
        } else if ((*c == '.' || *c == ',' || *c == ' ') && digits && dots < 3) {
            *o++ = '.';
            dots++;
            digits = value = 0;
        }
    }
    if (digits && dots < 3 && (!value || value > 25)) *o++ = '.';
    *o = 0;
}

bool ipd_address_draft(const char *text) {
    int digits = 0, value = 0, dots = 0;
    for (const char *c = text; *c; c++) {
        if (*c == '.') {
            if (++dots > 3) return false;
            digits = value = 0;
        } else if (*c >= '0' && *c <= '9') {
            value = value * 10 + (*c - '0');
            if (++digits > 3 || value > 255) return false;
        } else return false;
    }
    return true;
}

void ipd_address_rest(const char *text, char out[16]) {
    *out = 0;
    if (!ipd_address_draft(text)) return;
    int dots = 0;
    for (const char *c = text; *c; c++) dots += *c == '.';
    size_t n = strlen(text);
    if (!n || text[n - 1] == '.') strcat(out, "000");
    for (; dots < 3; dots++) strcat(out, ".000");
}

bool ipd_port_draft(const char *text) {
    if (*text == '0') return false;
    int value = 0;
    for (const char *c = text; *c; c++) {
        if (*c < '0' || *c > '9') return false;
        value = value * 10 + (*c - '0');
        if (value > 65535) return false;
    }
    return true;
}

const char *ipd_code_mask(const char *typed, char out[8]) {
    int n = 0;
    for (const char *c = typed; *c && n < 7; c++) {
        if (*c < '0' || *c > '9') continue;
        if (n == 3) out[n++] = ' ';
        out[n++] = *c;
    }
    out[n] = 0;
    return &"000 000"[n];
}
