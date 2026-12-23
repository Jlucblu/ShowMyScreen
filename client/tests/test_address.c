#include "IPDAddress.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>

int main(void) {
    char ip[16] = "keep";
    uint16_t port = 7;
    bool bad;
    assert(ipd_address_parse("192.168.1.10", "47801", ip, &port, &bad) && !strcmp(ip, "192.168.1.10") && port == 47801);
    assert(ipd_address_parse("  10.0.0.2\n", " 1 ", ip, &port, &bad) && !strcmp(ip, "10.0.0.2") && port == 1);
    assert(ipd_address_parse("255.255.255.255", "80", ip, &port, &bad) == false && !bad);
    strcpy(ip, "keep"); port = 7;
    const char *ips[] = {"", " ", "1.2.3", "1.2.3.4.5", "256.1.1.1", "1.2.3.4x", "host.local", "0.0.0.0", "224.0.0.1", "1111111111111111111"};
    for (size_t i = 0; i < sizeof ips / sizeof *ips; i++) assert(!ipd_address_parse(ips[i], "47801", ip, &port, &bad) && !bad);
    const char *ports[] = {"", "0", "65536", "99999", "123456", "-1", "+5", "80a", "8 0"};
    for (size_t i = 0; i < sizeof ports / sizeof *ports; i++) assert(!ipd_address_parse("1.2.3.4", ports[i], ip, &port, &bad) && bad);
    assert(!ipd_address_parse(NULL, "1", ip, &port, NULL) && !ipd_address_parse("1.2.3.4", NULL, ip, &port, NULL));
    assert(!strcmp(ip, "keep") && port == 7);
    assert(ipd_address_parse("1.2.3.4", "65535", ip, &port, &bad) && port == 65535);
    assert(ipd_code_matches("012345", "012 345") && ipd_code_matches(" 012 345 ", "012 345"));
    const char *codes[] = {"", " ", "012", "01234", "0123456", "012346", "12345", "012-345", "x12345"};
    for (size_t i = 0; i < sizeof codes / sizeof *codes; i++) assert(!ipd_code_matches(codes[i], "012 345"));
    assert(!ipd_code_matches("", "") && !ipd_code_matches(NULL, "1") && !ipd_code_matches("1", NULL));

    // typed one character at a time: the dots come by themselves, a dot typed on top changes nothing
    const char *typed[][2] = {{"192.168.1.10", "192.168.1.10"}, {"192168110", "192.168.110."}, {"10.0.0.2", "10.0.0.2"}, {"10002", "100.0.2"},
        {"172,16 5.4", "172.16.5.4"}, {"300", "30.0."}, {"256", "25.6"}, {"...1", "1"}, {"1.2.3.4.5", "1.2.3.45"}, {"1.2.3.300", "1.2.3.30"}, {"a1b.c2", "1.2"}};
    for (size_t i = 0; i < sizeof typed / sizeof *typed; i++) {
        char now[17] = "";
        for (const char *c = typed[i][0]; *c; c++) {
            size_t n = strlen(now);
            now[n] = *c; now[n + 1] = 0;
            char next[16];
            ipd_address_mask(now, next);
            strcpy(now, next);
        }
        if (strcmp(now, typed[i][1])) printf("%s: %s, not %s\n", typed[i][0], now, typed[i][1]);
        assert(!strcmp(now, typed[i][1]));
    }
    const char *drafts[] = {"", "1", "192.", "192..1.1", ".1", "255.255.255.255", "1.2.3."}, *not[] = {"256", "1.2.3.4.", "1921.1", "1 2", "a", "192168.1.1"};
    for (size_t i = 0; i < sizeof drafts / sizeof *drafts; i++) assert(ipd_address_draft(drafts[i]));
    for (size_t i = 0; i < sizeof not / sizeof *not; i++) assert(!ipd_address_draft(not[i]));
    const char *rests[][2] = {{"", "000.000.000.000"}, {"19", ".000.000.000"}, {"192.", "000.000.000"}, {"192.168.1.", "000"}, {"192.168.1.1", ""}, {"nonsense", ""}};
    for (size_t i = 0; i < sizeof rests / sizeof *rests; i++) { char r[16]; ipd_address_rest(rests[i][0], r); assert(!strcmp(r, rests[i][1])); }

    const char *keys[][3] = {{"", "", "000 000"}, {"24", "24", "0 000"}, {"244", "244", " 000"}, {"2445", "244 5", "00"}, {"244 551", "244 551", ""}, {"24455199", "244 551", ""}, {"2-4x4 5", "244 5", "00"}};
    for (size_t i = 0; i < sizeof keys / sizeof *keys; i++) {
        char m[8];
        const char *rest = ipd_code_mask(keys[i][0], m);
        assert(!strcmp(m, keys[i][1]) && !strcmp(rest, keys[i][2]));
    }

    const char *portDrafts[] = {"", "1", "80", "47801", "65535"}, *noPorts[] = {"0", "080", "65536", "70000", "478011", "8a", " 80", "-1", "99999999999999"};
    for (size_t i = 0; i < sizeof portDrafts / sizeof *portDrafts; i++) assert(ipd_port_draft(portDrafts[i]));
    for (size_t i = 0; i < sizeof noPorts / sizeof *noPorts; i++) assert(!ipd_port_draft(noPorts[i]));
    puts("address: ok");
    return 0;
}
