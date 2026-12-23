// The list of trusted computers: adding, listing, forgetting. Works in this tool's own defaults and cleans up.
#import "IPDSecure.h"
#include <assert.h>

int main(void) {
    @autoreleasepool {
        [NSUserDefaults.standardUserDefaults removeObjectForKey:@"ipd.trustedHosts"];
        IPDSecure *s = IPDSecure.shared;
        uint8_t a[32], b[32];
        memset(a, 0x0a, 32);
        memset(b, 0x0b, 32);
        assert(s.trustedHosts.count == 0);
        [s forgetKey:@"0a"]; // nothing there: nothing happens
        [s trustKey:a name:@"one"];
        [s trustKey:b name:@"two"];
        assert(s.trustedHosts.count == 2);
        NSString *ka = [s.trustedHosts allKeysForObject:@"one"].firstObject;
        assert(ka.length == 64 && [ka hasPrefix:@"0a0a0a0a0a0a0a0a"]);
        [s forgetKey:[ka substringToIndex:16]]; // only by the whole key
        assert(s.trustedHosts.count == 2);
        [s forgetKey:ka];
        assert(s.trustedHosts.count == 1 && ![s trustedNameForKey:a] && [[s trustedNameForKey:b] isEqualToString:@"two"]);
        assert(![s isTrustedKeyPrefix:@"0a0a0a0a0a0a0a0a"] && [s isTrustedKeyPrefix:@"0b0b0b0b0b0b0b0b"]);
        [NSUserDefaults.standardUserDefaults removeObjectForKey:@"ipd.trustedHosts"];
        puts("trusted: ok");
    }
    return 0;
}
