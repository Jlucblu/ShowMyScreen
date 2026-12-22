// Small line icons drawn with Core Graphics (iOS 10 has no symbol set). Pure C, so they can be
// rendered on the Mac to look at them (make -C client icons-preview). The context is y-down
// (UIKit's); the icon fills the rectangle (0, 0, w, h).
#pragma once
#include <CoreGraphics/CoreGraphics.h>
#include <stdbool.h>

#define IPD_SPEED_AUTO 3 // ipd_icon_speed's position for the automatic stream mode: "auto" instead of the needle

// Three bars of a chart: the statistics overlay.
void ipd_icon_stats(CGContextRef c, CGFloat s, CGColorRef color);
// The same with the middle and right bars swapped: the statistics are on.
void ipd_icon_stats_on(CGContextRef c, CGFloat s, CGColorRef color);
// A keyboard: rounded outline, two rows of keys and a space bar.
void ipd_icon_keyboard(CGContextRef c, CGFloat s, CGColorRef color);
// A speedometer for the stream mode, the needle on one of its three ticks with a trail that grows to the
// right: position 0 left (full sharpness), 1 the top (balance), 2 right (low latency, the smallest stream);
// IPD_SPEED_AUTO: the automatic mode.
void ipd_icon_speed(CGContextRef c, CGFloat s, CGColorRef color, int position);
// The bitrate cap: its number (Mbit/s) over the steps of this link, lit up to it (at most 3).
void ipd_icon_rate(CGContextRef c, CGFloat s, CGColorRef color, int mbit, const int *steps, int n);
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
// A battery w × h (about 2:1): a bolt while charging, otherwise filled to level (0…1; < 0 = unknown).
void ipd_icon_battery(CGContextRef c, CGFloat w, CGFloat h, CGColorRef color, double level, bool charging);
