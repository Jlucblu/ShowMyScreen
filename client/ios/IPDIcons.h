// Small line icons drawn with Core Graphics (iOS 10 has no symbol set). Pure C, so they can be
// rendered on the Mac to look at them (make -C client icons-preview). The context is y-down
// (UIKit's); the icon fills the rectangle (0, 0, w, h).
#pragma once
#include <CoreGraphics/CoreGraphics.h>
#include <stdbool.h>

// Three bars of a chart, outlined with round ends: the statistics overlay.
void ipd_icon_stats(CGContextRef c, CGFloat s, CGColorRef color);
// The same with the middle and right bars swapped and the colour faintly inside: the statistics are on.
void ipd_icon_stats_on(CGContextRef c, CGFloat s, CGColorRef color);
// A keyboard: rounded outline, two rows of keys and a space bar.
void ipd_icon_keyboard(CGContextRef c, CGFloat s, CGColorRef color);
// A speedometer for the stream mode, the needle on one of its three ticks with a trail that grows to the
// right: position 0 left (full sharpness), 1 the top (balance), 2 right (low latency, the smallest stream).
// (a position between two ticks: the needle on its way)
void ipd_icon_speed(CGContextRef c, CGFloat s, CGColorRef color, double position);
// The bitrate cap: its number (Mbit/s) over the steps of this link, lit up to it (at most 3);
// autoBars > 0: automatic, the word "auto" over as many bars as the host's automatic steps on this link, lit by where
// the cap is now between the lowest and the highest step; 0: the number.
void ipd_icon_rate(CGContextRef c, CGFloat s, CGColorRef color, int mbit, const int *steps, int n, int autoBars);
// the host's automatic steps (host/src/autorate.rs): 8, 11, 14, 17, 20 over Wi-Fi, 40 over the cable
#define IPD_AUTO_BARS_WIFI 5
#define IPD_AUTO_BARS_CABLE 1
// How many of them are lit: 1 at the lowest step (or below) … all at the highest.
int ipd_auto_bars(int mbit, const int *steps, int n, int bars);
// A gear: the menu (the floating panel's first button).
void ipd_icon_gear(CGContextRef c, CGFloat s, CGColorRef color);
// A trackpad with a finger's dot: the pointer moves as on a trackpad (the floating panel).
void ipd_icon_trackpad(CGContextRef c, CGFloat s, CGColorRef color);
// A padlock (sketch 004): open, or shut — view only, input from the iPad is off (the floating panel).
void ipd_icon_lock(CGContextRef c, CGFloat s, CGColorRef color, bool locked);
// The power sign: disconnect.
void ipd_icon_power(CGContextRef c, CGFloat s, CGColorRef color);
// A stopwatch: the disconnect timer.
void ipd_icon_timer(CGContextRef c, CGFloat s, CGColorRef color);
// The menu's rows and tabs (sketch 010): a loudspeaker with two waves, a display on its stand, a clock.
void ipd_icon_sound(CGContextRef c, CGFloat s, CGColorRef color);
void ipd_icon_display(CGContextRef c, CGFloat s, CGColorRef color);
void ipd_icon_clock(CGContextRef c, CGFloat s, CGColorRef color);
// A battery w × h (about 2:1): a bolt while charging, otherwise filled to level (0…1; < 0 = unknown).
void ipd_icon_battery(CGContextRef c, CGFloat w, CGFloat h, CGColorRef color, double level, bool charging);
