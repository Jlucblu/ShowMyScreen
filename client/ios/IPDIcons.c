#include "IPDIcons.h"
#include <CoreText/CoreText.h>
#include <math.h>

// iOS aborts on a corner larger than half the rectangle (a nearly empty battery is a thin sliver)
static void roundRect(CGContextRef c, CGRect r, CGFloat radius) {
    CGFloat most = (r.size.width < r.size.height ? r.size.width : r.size.height) / 2;
    if (radius > most) radius = most;
    if (radius < 0) radius = 0;
    CGPathRef p = CGPathCreateWithRoundedRect(r, radius, radius, NULL);
    CGContextAddPath(c, p);
    CGPathRelease(p);
}

// Three outlined bars with round ends; fill: how much of the colour goes inside them.
static void statsBars(CGContextRef c, CGFloat s, CGColorRef color, const CGFloat heights[3], CGFloat fill) {
    const CGFloat bw = 0.22 * s, lw = 0.06 * s, bottom = 0.9 * s;
    CGRect bars[3];
    for (int i = 0; i < 3; i++) bars[i] = CGRectMake((0.09 + 0.3 * i) * s, bottom - heights[i] * s, bw, heights[i] * s);
    if (fill > 0) {
        CGColorRef inside = CGColorCreateCopyWithAlpha(color, CGColorGetAlpha(color) * fill);
        CGContextSetFillColorWithColor(c, inside);
        for (int i = 0; i < 3; i++) roundRect(c, CGRectInset(bars[i], lw, lw), bw); // round ends: clamped to half the width
        CGContextFillPath(c);
        CGColorRelease(inside);
    }
    CGContextSetStrokeColorWithColor(c, color);
    CGContextSetLineWidth(c, lw);
    for (int i = 0; i < 3; i++) roundRect(c, CGRectInset(bars[i], lw / 2, lw / 2), bw);
    CGContextStrokePath(c);
}

void ipd_icon_stats(CGContextRef c, CGFloat s, CGColorRef color) {
    static const CGFloat rising[3] = {0.36, 0.58, 0.8};
    statsBars(c, s, color, rising, 0);
}

void ipd_icon_stats_on(CGContextRef c, CGFloat s, CGColorRef color) {
    static const CGFloat peak[3] = {0.36, 0.8, 0.58}; // the middle and right bars swapped
    statsBars(c, s, color, peak, 0.35);
}

void ipd_icon_keyboard(CGContextRef c, CGFloat s, CGColorRef color) {
    CGFloat lw = 0.06 * s;
    CGRect body = CGRectMake(0.05 * s + lw / 2, 0.2 * s, 0.9 * s - lw, 0.6 * s);
    CGContextSetStrokeColorWithColor(c, color);
    CGContextSetLineWidth(c, lw);
    roundRect(c, body, 0.08 * s);
    CGContextStrokePath(c);
    CGContextSetFillColorWithColor(c, color);
    CGFloat k = 0.09 * s, gap = (0.7 * s - 5 * k) / 4;
    for (int row = 0; row < 2; row++)
        for (int i = 0; i < 5; i++)
            CGContextAddRect(c, CGRectMake(0.15 * s + i * (k + gap), (0.31 + row * 0.15) * s, k, k));
    CGContextAddRect(c, CGRectMake(0.3 * s, 0.61 * s, 0.4 * s, k));
    CGContextFillPath(c);
}

// Bold text in the context's fill colour, centred on cx, its baseline at y (the context is y-down).
static void draw_text(CGContextRef c, CFStringRef text, CGFloat size, CGFloat cx, CGFloat y) {
    CTFontRef font = CTFontCreateUIFontForLanguage(kCTFontUIFontEmphasizedSystem, size, NULL);
    CFStringRef keys[] = {kCTFontAttributeName, kCTForegroundColorFromContextAttributeName};
    CFTypeRef vals[] = {font, kCFBooleanTrue};
    CFDictionaryRef attr = CFDictionaryCreate(NULL, (const void **)keys, (const void **)vals, 2, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    CFAttributedStringRef as = CFAttributedStringCreate(NULL, text, attr);
    CTLineRef line = CTLineCreateWithAttributedString(as);
    double width = CTLineGetTypographicBounds(line, NULL, NULL, NULL);
    CGContextSaveGState(c);
    CGContextSetTextMatrix(c, CGAffineTransformMakeScale(1, -1));
    CGContextSetTextPosition(c, cx - width / 2, y);
    CTLineDraw(line, c);
    CGContextRestoreGState(c);
    CFRelease(line);
    CFRelease(as);
    CFRelease(attr);
    CFRelease(font);
}

int ipd_auto_bars(int mbit, const int *steps, int n, int bars) {
    int lo = steps[0], hi = steps[n - 1];
    if (mbit >= hi) return bars;
    if (mbit <= lo) return 1;
    return 1 + ((mbit - lo) * (bars - 1) + (hi - lo) / 2) / (hi - lo);
}

void ipd_icon_rate(CGContextRef c, CGFloat s, CGColorRef color, int mbit, const int *steps, int n, int autoBars) {
    CGContextSetFillColorWithColor(c, color);
    const bool automatic = autoBars > 0;
    if (automatic) {
        draw_text(c, CFSTR("auto"), 0.4 * s, 0.5 * s, 0.56 * s);
    } else {
        CFStringRef num = CFStringCreateWithFormat(NULL, NULL, CFSTR("%d"), mbit);
        draw_text(c, num, 0.54 * s, 0.5 * s, 0.6 * s);
        CFRelease(num);
    }
    CGColorRef faint = CGColorCreateCopyWithAlpha(color, CGColorGetAlpha(color) * 0.35);
    int bars = automatic ? autoBars : n, lit = 0;
    if (automatic) lit = ipd_auto_bars(mbit, steps, n, bars);
    else while (lit < n && steps[lit] <= mbit) lit++;
    const CGFloat gap = (automatic ? 0.05 : 0.06) * s, w = automatic ? (0.86 * s - (bars - 1) * gap) / bars : 0.24 * s;
    const CGFloat h = 0.09 * s, y = 0.76 * s, x0 = 0.5 * s - (bars * w + (bars - 1) * gap) / 2;
    for (int i = 0; i < bars; i++) {
        CGContextSetFillColorWithColor(c, i < lit ? color : faint);
        roundRect(c, CGRectMake(x0 + i * (w + gap), y, w, h), h); // round ends
        CGContextFillPath(c);
    }
    CGColorRelease(faint);
}

void ipd_icon_speed(CGContextRef c, CGFloat s, CGColorRef color, double position) {
    CGFloat cx = 0.5 * s, cy = 0.64 * s, r = 0.4 * s, lw = 0.07 * s;
    CGContextSetStrokeColorWithColor(c, color);
    CGContextSetFillColorWithColor(c, color);
    CGContextSetLineWidth(c, lw);
    CGContextSetLineCap(c, kCGLineCapRound);
    // the dial: the upper half (y-down: angles grow clockwise, π is left, 1.5π up, 2π right)
    CGContextAddArc(c, cx, cy, r, M_PI + 0.12, 2 * M_PI - 0.12, 0);
    CGContextStrokePath(c);
    // ticks at the left, the top and the right
    for (int i = 0; i < 3; i++) {
        double a = M_PI + 0.35 + i * (M_PI - 0.7) / 2;
        CGContextMoveToPoint(c, cx + cos(a) * r * 0.78, cy + sin(a) * r * 0.78);
        CGContextAddLineToPoint(c, cx + cos(a) * r * 0.62, cy + sin(a) * r * 0.62);
    }
    CGContextSetLineWidth(c, lw * 0.7);
    CGContextStrokePath(c);
    // the needle, on the tick of the position (out of range: clamped)
    double p = position < 0 ? 0 : position > 2 ? 2 : position;
    double a = M_PI + 0.35 + p * (M_PI - 0.7) / 2;
    // its trail, a comet's tail: full by the needle, narrowing towards the rim and fading to nothing at its
    // end. The further right, the longer: short at the first tick, long at the second, longest at the third.
    double len = 0.4 + 0.95 * p, ro = r * 0.9;
    const int steps = 24;
    CGContextSaveGState(c);
    // the shape: the rim from the needle back to the end, then an inner edge that rises from the rim at
    // the end to the hub at the needle
    CGContextMoveToPoint(c, cx + cos(a) * ro, cy + sin(a) * ro);
    CGContextAddArc(c, cx, cy, ro, a, a - len, 1);
    for (int i = steps; i >= 0; i--) {
        double t = (double)i / steps, at = a - len * t, ri = ro * pow(t, 0.8); // t: 0 at the needle, 1 at the end
        CGContextAddLineToPoint(c, cx + cos(at) * ri, cy + sin(at) * ri);
    }
    CGContextClosePath(c);
    CGContextClip(c);
    // inside it, nested wedges from further back up to the needle: their faint layers add up towards it
    // (no seams, as side-by-side slices leave)
    CGColorRef tc = CGColorCreateCopyWithAlpha(color, CGColorGetAlpha(color) * 0.045);
    CGContextSetFillColorWithColor(c, tc);
    CGColorRelease(tc);
    for (int i = 1; i <= steps; i++) {
        CGContextMoveToPoint(c, cx, cy);
        CGContextAddArc(c, cx, cy, ro, a - len * i / steps, a, 0);
        CGContextClosePath(c);
        CGContextFillPath(c);
    }
    CGContextRestoreGState(c);
    CGContextSetFillColorWithColor(c, color);
    CGContextSetLineWidth(c, lw);
    CGContextMoveToPoint(c, cx, cy);
    CGContextAddLineToPoint(c, cx + cos(a) * r * 0.85, cy + sin(a) * r * 0.85);
    CGContextStrokePath(c);
    CGContextAddEllipseInRect(c, CGRectMake(cx - 0.08 * s, cy - 0.08 * s, 0.16 * s, 0.16 * s));
    CGContextFillPath(c);
}

void ipd_icon_battery(CGContextRef c, CGFloat w, CGFloat h, CGColorRef color, double level, bool charging) {
    CGFloat lw = h * 0.1, nub = w * 0.08;
    CGRect body = CGRectMake(lw / 2, lw / 2, w - nub - lw, h - lw);
    CGContextSetStrokeColorWithColor(c, color);
    CGContextSetFillColorWithColor(c, color);
    CGContextSetLineWidth(c, lw);
    roundRect(c, body, h * 0.18);
    CGContextStrokePath(c);
    roundRect(c, CGRectMake(w - nub, h * 0.32, nub, h * 0.36), nub * 0.4);
    CGContextFillPath(c);
    CGRect in = CGRectInset(body, lw * 1.5, lw * 1.5);
    if (charging) {
        // a bolt across the middle of the body
        CGFloat x = in.origin.x, y = in.origin.y, iw = in.size.width, ih = in.size.height;
        CGPoint bolt[] = {
            {x + iw * 0.56, y - ih * 0.05}, {x + iw * 0.30, y + ih * 0.58}, {x + iw * 0.49, y + ih * 0.58},
            {x + iw * 0.42, y + ih * 1.05}, {x + iw * 0.70, y + ih * 0.40}, {x + iw * 0.51, y + ih * 0.40},
        };
        CGContextAddLines(c, bolt, 6);
        CGContextClosePath(c);
        CGContextFillPath(c);
    } else if (level >= 0) {
        if (level > 1) level = 1;
        in.size.width *= level < 0.06 ? 0.06 : level;
        roundRect(c, in, h * 0.08);
        CGContextFillPath(c);
    }
}

void ipd_icon_timer(CGContextRef c, CGFloat s, CGColorRef color) {
    CGFloat cx = 0.5 * s, cy = 0.56 * s, r = 0.36 * s, lw = 0.09 * s;
    CGContextSetStrokeColorWithColor(c, color);
    CGContextSetFillColorWithColor(c, color);
    CGContextSetLineWidth(c, lw);
    CGContextSetLineCap(c, kCGLineCapRound);
    CGContextAddEllipseInRect(c, CGRectMake(cx - r, cy - r, 2 * r, 2 * r));
    CGContextStrokePath(c);
    // the hand at the top, the crown above
    CGContextMoveToPoint(c, cx, cy);
    CGContextAddLineToPoint(c, cx, cy - 0.6 * r);
    CGContextMoveToPoint(c, cx - 0.12 * s, 0.07 * s);
    CGContextAddLineToPoint(c, cx + 0.12 * s, 0.07 * s);
    CGContextStrokePath(c);
}

void ipd_icon_gear(CGContextRef c, CGFloat s, CGColorRef color) {
    // drawn on a 36-unit square, as in the sketch: a ring (13 out, 6 in) and ten teeth from 11 to 17
    CGFloat k = s / 36, cx = s / 2, cy = s / 2;
    CGContextSetFillColorWithColor(c, color);
    CGContextAddArc(c, cx, cy, 13 * k, 0, 2 * M_PI, 0);
    CGContextClosePath(c);
    CGContextAddArc(c, cx, cy, 6 * k, 0, 2 * M_PI, 0);
    CGContextClosePath(c);
    CGContextEOFillPath(c);
    for (int i = 0; i < 10; i++) {
        double a = i * M_PI / 5, ca = cos(a), sa = sin(a);
        // the tooth (-3.6, -11) (-2.5, -17) (2.5, -17) (3.6, -11), turned by a
        const CGFloat pts[4][2] = {{-3.6, -11}, {-2.5, -17}, {2.5, -17}, {3.6, -11}};
        for (int j = 0; j < 4; j++) {
            CGFloat x = pts[j][0] * ca - pts[j][1] * sa, y = pts[j][0] * sa + pts[j][1] * ca;
            if (j == 0) CGContextMoveToPoint(c, cx + x * k, cy + y * k);
            else CGContextAddLineToPoint(c, cx + x * k, cy + y * k);
        }
        CGContextClosePath(c);
    }
    CGContextFillPath(c);
}

void ipd_icon_trackpad(CGContextRef c, CGFloat s, CGColorRef color) {
    const CGFloat k = s / 32; // drawn on the sketch's 32-unit grid (ui-sketches/004)
    CGContextSetStrokeColorWithColor(c, color);
    CGContextSetLineWidth(c, 1.9 * k);
    CGContextSetLineCap(c, kCGLineCapRound);
    roundRect(c, CGRectMake(2 * k, 5 * k, 28 * k, 22 * k), 4 * k);
    CGContextStrokePath(c);
    CGContextMoveToPoint(c, 2 * k, 21 * k);
    CGContextAddLineToPoint(c, 30 * k, 21 * k);
    CGContextMoveToPoint(c, 16 * k, 21 * k);
    CGContextAddLineToPoint(c, 16 * k, 27 * k);
    CGContextStrokePath(c);
    // a quarter circle round the finger's dot (upper left)
    CGContextAddArc(c, 16 * k, 15 * k, 6 * k, M_PI, 1.5 * M_PI, false);
    CGContextStrokePath(c);
    CGContextSetFillColorWithColor(c, color);
    CGContextAddEllipseInRect(c, CGRectMake(13.5 * k, 12.5 * k, 5 * k, 5 * k));
    CGContextFillPath(c);
}

void ipd_icon_lock(CGContextRef c, CGFloat s, CGColorRef color, bool locked) {
    const CGFloat k = s / 32; // the sketch's 32-unit grid: the body 20 x 15 at (6, 14), the shackle r 6
    CGContextSetStrokeColorWithColor(c, color);
    CGContextSetLineWidth(c, 2.1 * k);
    CGContextSetLineCap(c, kCGLineCapRound);
    CGContextSetLineJoin(c, kCGLineJoinRound);
    roundRect(c, CGRectMake(6 * k, 14 * k, 20 * k, 15 * k), 3 * k);
    CGContextStrokePath(c);
    // open: the shackle stands to the right, one leg out of the body; shut: centred over it
    CGFloat cx = (locked ? 16 : 21) * k;
    CGContextMoveToPoint(c, cx - 6 * k, 14 * k);
    CGContextAddLineToPoint(c, cx - 6 * k, 9 * k);
    CGContextAddArc(c, cx, 9 * k, 6 * k, M_PI, 2 * M_PI, 0); // y-down: through the top
    CGContextAddLineToPoint(c, cx + 6 * k, 14 * k);
    CGContextStrokePath(c);
    CGContextMoveToPoint(c, 16 * k, 20 * k); // the keyhole
    CGContextAddLineToPoint(c, 16 * k, 23 * k);
    CGContextStrokePath(c);
}

void ipd_icon_power(CGContextRef c, CGFloat s, CGColorRef color) {
    // a 32-unit square: the bar from (16, 3) to (16, 16), the ring open at the top (radius 12 about (16, 17))
    CGFloat k = s / 32;
    CGContextSetStrokeColorWithColor(c, color);
    CGContextSetLineWidth(c, 2.5 * k);
    CGContextSetLineCap(c, kCGLineCapRound);
    CGContextMoveToPoint(c, 16 * k, 3 * k);
    CGContextAddLineToPoint(c, 16 * k, 16 * k);
    CGContextStrokePath(c);
    // y-down: growing angles go clockwise, through the bottom — from the right of the gap to its left
    CGContextAddArc(c, 16 * k, 17 * k, 12 * k, -0.994, 4.136, 0);
    CGContextStrokePath(c);
}

// the sketch's 24-unit grid, lines 1.8 units wide with round ends; returns the unit
static CGFloat menuPen(CGContextRef c, CGFloat s, CGColorRef color) {
    const CGFloat k = s / 24;
    CGContextSetStrokeColorWithColor(c, color);
    CGContextSetLineWidth(c, 1.8 * k);
    CGContextSetLineCap(c, kCGLineCapRound);
    CGContextSetLineJoin(c, kCGLineJoinRound);
    return k;
}

void ipd_icon_sound(CGContextRef c, CGFloat s, CGColorRef color) {
    const CGFloat k = menuPen(c, s, color);
    const CGPoint cone[] = {{3 * k, 14 * k}, {7 * k, 14 * k}, {12 * k, 18 * k}, {12 * k, 6 * k}, {7 * k, 10 * k}, {3 * k, 10 * k}};
    CGContextAddLines(c, cone, 6);
    CGContextClosePath(c);
    CGContextMoveToPoint(c, 16 * k, 9 * k);
    CGContextAddQuadCurveToPoint(c, 19 * k, 12 * k, 16 * k, 15 * k);
    CGContextMoveToPoint(c, 19 * k, 6 * k);
    CGContextAddQuadCurveToPoint(c, 25 * k, 12 * k, 19 * k, 18 * k);
    CGContextStrokePath(c);
}

void ipd_icon_display(CGContextRef c, CGFloat s, CGColorRef color) {
    const CGFloat k = menuPen(c, s, color);
    CGContextAddRect(c, CGRectMake(3 * k, 4 * k, 18 * k, 13 * k));
    CGContextMoveToPoint(c, 8 * k, 21 * k);
    CGContextAddLineToPoint(c, 16 * k, 21 * k);
    CGContextMoveToPoint(c, 12 * k, 17 * k);
    CGContextAddLineToPoint(c, 12 * k, 21 * k);
    CGContextStrokePath(c);
}

void ipd_icon_clock(CGContextRef c, CGFloat s, CGColorRef color) {
    const CGFloat k = menuPen(c, s, color);
    CGContextAddEllipseInRect(c, CGRectMake(3 * k, 3 * k, 18 * k, 18 * k));
    CGContextMoveToPoint(c, 12 * k, 7 * k);
    CGContextAddLineToPoint(c, 12 * k, 13 * k);
    CGContextAddLineToPoint(c, 16 * k, 15 * k);
    CGContextStrokePath(c);
}
