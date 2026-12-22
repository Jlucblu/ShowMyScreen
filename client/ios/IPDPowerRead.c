// The power driver's own word (the I/O registry, where iOS takes "Not Charging" from). IOKit is not a public
// framework on iOS: looked up at run time, so without it (or without permission) the answer is "not known".
#include "IPDPower.h"
#include <CoreFoundation/CoreFoundation.h>
#include <dlfcn.h>
#include <stdio.h>

typedef unsigned int io_object;
static CFMutableDictionaryRef (*matching)(const char *);
static io_object (*find)(unsigned int, CFDictionaryRef);
static CFTypeRef (*property)(io_object, CFStringRef, CFAllocatorRef, unsigned int);
static int (*release)(io_object);

// 1 or 0; -1: absent
static int flag(io_object s, CFStringRef key) {
    CFTypeRef v = property(s, key, NULL, 0);
    if (!v) return -1;
    int r = -1, n = 0;
    if (CFGetTypeID(v) == CFBooleanGetTypeID()) r = CFBooleanGetValue((CFBooleanRef)v) ? 1 : 0;
    else if (CFGetTypeID(v) == CFNumberGetTypeID() && CFNumberGetValue((CFNumberRef)v, kCFNumberIntType, &n)) r = n != 0;
    CFRelease(v);
    return r;
}

int ipd_power_capable(char *raw, int rawLen) {
    static bool looked;
    if (!looked) { // main thread only
        looked = true;
        void *k = dlopen("/System/Library/Frameworks/IOKit.framework/IOKit", RTLD_LAZY);
        if (k) {
            matching = (CFMutableDictionaryRef (*)(const char *))dlsym(k, "IOServiceMatching");
            find = (io_object (*)(unsigned int, CFDictionaryRef))dlsym(k, "IOServiceGetMatchingService");
            property = (CFTypeRef (*)(io_object, CFStringRef, CFAllocatorRef, unsigned int))dlsym(k, "IORegistryEntryCreateCFProperty");
            release = (int (*)(io_object))dlsym(k, "IOObjectRelease");
        }
    }
    if (raw && rawLen > 0) snprintf(raw, (size_t)rawLen, "no access");
    if (!matching || !find || !property || !release) return -1;
    io_object s = find(0, matching("IOPMPowerSource")); // the driver's class differs by model, this parent does not
    if (!s) return -1;
    int connected = flag(s, CFSTR("ExternalConnected")), capable = flag(s, CFSTR("ExternalChargeCapable")), charging = flag(s, CFSTR("IsCharging"));
    release(s);
    if (raw && rawLen > 0) snprintf(raw, (size_t)rawLen, "connected %d, charge capable %d, charging %d", connected, capable, charging);
    return capable;
}
