// Renders the client's icons to a PNG on the Mac, to look at them before they reach the iPad.
#include "IPDIcons.h"
#include <ImageIO/ImageIO.h>
#include <stdio.h>

int main(int argc, char **argv) {
    const char *out = argc > 1 ? argv[1] : "icons.png";
    const int W = 1300, H = 320, S = 4; // drawn at 4x: 28 pt icons are 112 px
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    CGContextRef c = CGBitmapContextCreate(NULL, W * S, H * S, 8, 0, cs, kCGImageAlphaPremultipliedLast);
    CGContextSetRGBFillColor(c, 0.12, 0.12, 0.12, 1); // the picker's background
    CGContextFillRect(c, CGRectMake(0, 0, W * S, H * S));
    CGContextTranslateCTM(c, 0, H * S); // y-down like UIKit
    CGContextScaleCTM(c, S, -S);
    CGColorRef white = CGColorCreateGenericRGB(1, 1, 1, 1), dim = CGColorCreateGenericRGB(1, 1, 1, 0.35);
    CGColorRef green = CGColorCreateGenericRGB(0.4, 1, 0.4, 1);
    CGFloat x = 20;
    #define AT(dx, dy, body) do { CGContextSaveGState(c); CGContextTranslateCTM(c, dx, dy); body; CGContextRestoreGState(c); } while (0)
    AT(x, 20, ipd_icon_keyboard(c, 28, white)); x += 44;
    AT(x, 20, ipd_icon_stats(c, 28, white)); x += 44;
    AT(x, 20, ipd_icon_stats_on(c, 28, white)); x += 44;
    AT(x, 20, ipd_icon_stats(c, 28, dim)); x += 44;
    AT(x, 20, ipd_icon_speed(c, 28, white, 0)); x += 44;
    AT(x, 20, ipd_icon_speed(c, 28, white, 1)); x += 44;
    AT(x, 20, ipd_icon_speed(c, 28, white, 2)); x += 44;
    AT(x, 20, ipd_icon_gear(c, 28, white)); x += 44;
    AT(x, 20, ipd_icon_trackpad(c, 28, white)); x += 44;
    AT(x, 20, ipd_icon_lock(c, 28, white, false)); x += 44;
    AT(x, 20, ipd_icon_lock(c, 28, white, true)); x += 44;
    AT(x, 20, ipd_icon_power(c, 28, white)); x += 64;
    // the overlay: black strip, green text colour, battery 22 x 11 pt
    CGContextSetRGBFillColor(c, 0, 0, 0, 0.55);
    CGContextFillRect(c, CGRectMake(x - 6, 20, 150, 28));
    AT(x, 28, ipd_icon_battery(c, 22, 11, green, -1, true)); x += 34;
    AT(x, 28, ipd_icon_battery(c, 22, 11, green, 0.75, false)); x += 34;
    AT(x, 28, ipd_icon_battery(c, 22, 11, green, 0.15, false)); x += 34;
    AT(x, 28, ipd_icon_battery(c, 22, 11, green, -1, false));
    // large versions to check the shapes
    AT(20, 80, ipd_icon_keyboard(c, 100, white));
    AT(140, 80, ipd_icon_stats(c, 100, white));
    AT(260, 100, ipd_icon_battery(c, 120, 60, green, -1, true));
    AT(400, 100, ipd_icon_battery(c, 120, 60, green, 0.6, false));
    AT(560, 80, ipd_icon_speed(c, 100, white, 1));
    // the bitrate cap: over the cable 8, 20, 40; over Wi-Fi 14 of 8, 14, 20
    const int cable[] = {8, 20, 40}, wifi[] = {8, 14, 20};
    AT(20, 200, ipd_icon_stats_on(c, 100, CGColorCreateGenericRGB(0x62 / 255.0, 0xb8 / 255.0, 1, 1)));
    AT(140, 200, ipd_icon_stats(c, 100, white));
    AT(700, 80, ipd_icon_rate(c, 100, white, 8, cable, 3, 0));
    AT(820, 80, ipd_icon_rate(c, 100, white, 20, cable, 3, 0));
    AT(940, 80, ipd_icon_rate(c, 100, white, 40, cable, 3, 0));
    AT(1060, 80, ipd_icon_rate(c, 100, white, 14, wifi, 3, 0));
    AT(860, 20, ipd_icon_rate(c, 31, white, 8, cable, 3, 0));
    AT(904, 20, ipd_icon_rate(c, 31, white, 20, cable, 3, 0));
    AT(948, 20, ipd_icon_rate(c, 31, white, 40, cable, 3, 0));
    AT(992, 20, ipd_icon_rate(c, 31, white, 14, wifi, 3, 0));
    AT(1080, 20, ipd_icon_rate(c, 31, white, 11, wifi, 3, IPD_AUTO_BARS_WIFI));
    AT(1180, 80, ipd_icon_rate(c, 100, white, 11, wifi, 3, IPD_AUTO_BARS_WIFI));
    AT(1120, 20, ipd_icon_rate(c, 31, white, 40, cable, 3, IPD_AUTO_BARS_CABLE));
    AT(1300, 80, ipd_icon_rate(c, 100, white, 40, cable, 3, IPD_AUTO_BARS_CABLE));
    AT(1036, 20, ipd_icon_speed(c, 31, white, 0));
    CGImageRef img = CGBitmapContextCreateImage(c);
    CFURLRef url = CFURLCreateFromFileSystemRepresentation(NULL, (const UInt8 *)out, (CFIndex)strlen(out), false);
    CGImageDestinationRef d = CGImageDestinationCreateWithURL(url, CFSTR("public.png"), 1, NULL);
    CGImageDestinationAddImage(d, img, NULL);
    bool ok = CGImageDestinationFinalize(d);
    printf("%s %s\n", ok ? "wrote" : "failed", out);
    return ok ? 0 : 1;
}
