// Small line icons drawn with Core Graphics (iOS 10 has no symbol set). Pure C, so they can be
// rendered on the Mac to look at them (make -C client icons-preview). The context is y-down
// (UIKit's); the icon fills the rectangle (0, 0, w, h).
#pragma once
#include <CoreGraphics/CoreGraphics.h>
#include <stdbool.h>

// Three bars of a chart: the statistics overlay.
void ipd_icon_stats(CGContextRef c, CGFloat s, CGColorRef color);
// A keyboard: rounded outline, two rows of keys and a space bar.
void ipd_icon_keyboard(CGContextRef c, CGFloat s, CGColorRef color);
// A speedometer for the stream mode, the needle on one of its three ticks: position 0 left (low latency,
// the smallest stream), 1 the top (balance), 2 right (full sharpness).
void ipd_icon_speed(CGContextRef c, CGFloat s, CGColorRef color, int position);
// A gear: the menu (the floating panel's first button).
void ipd_icon_gear(CGContextRef c, CGFloat s, CGColorRef color);
// The power sign: disconnect.
void ipd_icon_power(CGContextRef c, CGFloat s, CGColorRef color);
// A stopwatch: the disconnect timer.
void ipd_icon_timer(CGContextRef c, CGFloat s, CGColorRef color);
// A battery w × h (about 2:1): a bolt while charging, otherwise filled to level (0…1; < 0 = unknown).
void ipd_icon_battery(CGContextRef c, CGFloat w, CGFloat h, CGColorRef color, double level, bool charging);
