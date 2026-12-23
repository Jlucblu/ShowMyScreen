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
    puts("address: ok");
    return 0;
}
