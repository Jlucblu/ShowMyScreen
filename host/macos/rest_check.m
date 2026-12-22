// R4 029: how sharp is the picture once the screen stops moving, and what would one sharp frame cost?
// Encodes 1 s of scrolling text the way the host does, then stops: like the host it re-encodes the last
// picture twice, 120 ms apart (capture sends nothing for a still screen). The first of them can be made
// sharp by capping its QP (MaxAllowedFrameQP). Prints each frame's size and, decoded here, its PSNR.
// Run: host/macos/rest-check.sh [kbit/s] [WxH] [cap QP for the first still frame, 0 = none]
#import <Foundation/Foundation.h>
#include "ipd_encoder.h"
#import <CoreMedia/CoreMedia.h>
#import <CoreText/CoreText.h>
#include <math.h>

enum { FPS = 60, MOVING = 60, STILL = 6, N = MOVING + STILL }; // the host re-encodes twice today; 6 to see the trend
static int W = 1280, H = 960;
static BOOL hard; // a busier picture: a photo-like noisy texture scrolling with the text, 4x faster
static CMSampleBufferRef outs[N];
static size_t sizes[N];

static void encoded(void *ref, void *frameRef, OSStatus st, VTEncodeInfoFlags f, CMSampleBufferRef sb) {
    int i = (int)(intptr_t)frameRef;
    if (st != noErr || !sb) return; // dropped (the rate control may skip a frame): reported by main
    sizes[i] = CMSampleBufferGetTotalSampleSize(sb);
    outs[i] = (CMSampleBufferRef)CFRetain(sb);
}

static void draw(CGContextRef c, int i) {
    CGContextSetRGBFillColor(c, 0.93, 0.93, 0.96, 1);
    CGContextFillRect(c, CGRectMake(0, 0, 1664, 1248));
    if (hard) { // small coloured tiles, a different pattern every row: hard to predict, like a photo
        int off = i * 24;
        for (int ty = -1; ty < 1248 / 16 + 1; ty++)
            for (int tx = 0; tx < 1664 / 16; tx++) {
                unsigned h = (unsigned)(tx * 73856093u ^ (ty + off / 16) * 19349663u);
                CGContextSetRGBFillColor(c, (h & 255) / 255.0, (h >> 8 & 255) / 255.0, (h >> 16 & 255) / 255.0, 1);
                CGContextFillRect(c, CGRectMake(tx * 16, ty * 16 + off % 16, 16, 16));
            }
    }
    CGRect win = CGRectMake(220, 80, 1100, 1000);
    CGContextSetRGBFillColor(c, 1, 1, 1, 1);
    CGContextFillRect(c, win);
    CTFontRef font = CTFontCreateWithName(CFSTR("Menlo"), 20, NULL);
    CGColorRef col = CGColorCreateGenericRGB(0.1, 0.1, 0.1, 1);
    NSDictionary *attr = @{(id)kCTFontAttributeName: (__bridge id)font, (id)kCTForegroundColorAttributeName: (__bridge id)col};
    CGContextSaveGState(c);
    CGContextClipToRect(c, CGRectInset(win, 10, 10));
    int scroll = i * (hard ? 24 : 6); // a brisk scroll
    for (int l = 0; l < 45; l++) {
        int line = l + scroll / 24;
        NSString *s = [NSString stringWithFormat:@"%5d  let frame_%d = encode(capture(display), bitrate: %d); // %d.%d ms", line, line % 97, (line * 37) % 9000, line % 30, line % 10];
        CFAttributedStringRef as = CFAttributedStringCreate(NULL, (__bridge CFStringRef)s, (__bridge CFDictionaryRef)attr);
        CTLineRef tl = CTLineCreateWithAttributedString(as);
        CGContextSetTextPosition(c, win.origin.x + 20, win.origin.y + win.size.height - 30 - l * 24 + scroll % 24);
        CTLineDraw(tl, c);
        CFRelease(tl); CFRelease(as);
    }
    CGContextRestoreGState(c);
    CGColorRelease(col);
    CFRelease(font);
}

static CVPixelBufferRef picture(int i) {
    CVPixelBufferRef pb;
    NSDictionary *attrs = @{(id)kCVPixelBufferIOSurfacePropertiesKey: @{}};
    CVPixelBufferCreate(NULL, W, H, kCVPixelFormatType_32BGRA, (__bridge CFDictionaryRef)attrs, &pb);
    CVPixelBufferLockBaseAddress(pb, 0);
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    CGContextRef c = CGBitmapContextCreate(CVPixelBufferGetBaseAddress(pb), W, H, 8, CVPixelBufferGetBytesPerRow(pb), cs,
                                           kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little);
    CGContextScaleCTM(c, W / 1664.0, H / 1248.0);
    draw(c, i);
    CGContextRelease(c);
    CGColorSpaceRelease(cs);
    CVPixelBufferUnlockBaseAddress(pb, 0);
    return pb;
}

static CVPixelBufferRef decodedFrame;
static void decoded(void *ref, void *frameRef, OSStatus st, VTDecodeInfoFlags f, CVImageBufferRef img, CMTime pts, CMTime dur) {
    if (decodedFrame) CVPixelBufferRelease(decodedFrame);
    decodedFrame = st == noErr && img ? CVPixelBufferRetain(img) : NULL;
}

static double psnr(CVPixelBufferRef a, CVPixelBufferRef b) {
    CVPixelBufferLockBaseAddress(a, kCVPixelBufferLock_ReadOnly);
    CVPixelBufferLockBaseAddress(b, kCVPixelBufferLock_ReadOnly);
    const uint8_t *pa = CVPixelBufferGetBaseAddress(a), *pb = CVPixelBufferGetBaseAddress(b);
    size_t ra = CVPixelBufferGetBytesPerRow(a), rb = CVPixelBufferGetBytesPerRow(b);
    double se = 0;
    for (int y = 0; y < H; y++)
        for (int x = 0; x < W; x++)
        { // luma only: 4:2:0 halves the colour detail whatever the bitrate, sharpness is in the luma
            const uint8_t *s = pa + y * ra + x * 4, *t = pb + y * rb + x * 4;
            double d = 0.114 * (s[0] - t[0]) + 0.587 * (s[1] - t[1]) + 0.299 * (s[2] - t[2]);
            se += d * d;
        }
    CVPixelBufferUnlockBaseAddress(a, kCVPixelBufferLock_ReadOnly);
    CVPixelBufferUnlockBaseAddress(b, kCVPixelBufferLock_ReadOnly);
    double mse = se / ((double)W * H);
    return mse > 0 ? 10 * log10(255.0 * 255.0 / mse) : 99;
}

int main(int argc, char **argv) {
    @autoreleasepool {
        int kbps = argc > 1 ? atoi(argv[1]) : 8000;
        if (argc > 2) sscanf(argv[2], "%dx%d", &W, &H);
        int cap = argc > 3 ? atoi(argv[3]) : 0;
        hard = argc > 4 && !strcmp(argv[4], "hard");
        NSDictionary *spec = @{(__bridge NSString *)kVTVideoEncoderSpecification_EnableLowLatencyRateControl: @YES};
        VTCompressionSessionRef e;
        OSStatus st = VTCompressionSessionCreate(NULL, W, H, kCMVideoCodecType_H264, (__bridge CFDictionaryRef)spec, NULL, NULL, encoded, NULL, &e);
        if (st) { fprintf(stderr, "VTCompressionSessionCreate %d\n", (int)st); return 1; }
        ipdConfigureEncoder(e, FPS, kbps, YES);
        CVPixelBufferRef last = NULL;
        int64_t ms = 0;
        for (int i = 0; i < N; i++) {
            BOOL still = i >= MOVING;
            if (!still) { if (last) CVPixelBufferRelease(last); last = picture(i); }
            ms += still ? 120 : 1000 / FPS;
            if (still && i == MOVING && cap) ipdSetProp(e, kVTCompressionPropertyKey_MaxAllowedFrameQP, (__bridge CFTypeRef)@(cap));
            if (still && i == MOVING + 1 && cap) ipdSetProp(e, kVTCompressionPropertyKey_MaxAllowedFrameQP, (__bridge CFTypeRef)@51);
            st = VTCompressionSessionEncodeFrame(e, last, CMTimeMake(ms, 1000), kCMTimeInvalid, NULL, (void *)(intptr_t)i, NULL);
            if (!st) st = VTCompressionSessionCompleteFrames(e, kCMTimeInvalid);
            if (st) { fprintf(stderr, "frame %d failed (%d)\n", i, (int)st); return 1; }
            if (!outs[i]) printf("frame %d dropped by the rate control\n", i);
        }
        NSDictionary *dst = @{(id)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA)};
        VTDecompressionSessionRef d;
        VTDecompressionOutputCallbackRecord cb = {decoded, NULL};
        st = VTDecompressionSessionCreate(NULL, CMSampleBufferGetFormatDescription(outs[0]), NULL, (__bridge CFDictionaryRef)dst, &cb, &d);
        if (st) { fprintf(stderr, "decoder %d\n", (int)st); return 1; }
        size_t movingMax = 0, movingSum = 0;
        for (int i = 0; i < N; i++) {
            VTDecodeInfoFlags info;
            if (!outs[i]) continue;
            VTDecompressionSessionDecodeFrame(d, outs[i], 0, NULL, &info);
            VTDecompressionSessionWaitForAsynchronousFrames(d);
            if (i > 0 && i < MOVING) { movingSum += sizes[i]; if (sizes[i] > movingMax) movingMax = sizes[i]; }
            if (i == MOVING - 1 || i >= MOVING) {
                CVPixelBufferRef src = picture(i < MOVING ? i : MOVING - 1);
                if (i < MOVING) printf("last moving    %6zu bytes  PSNR %.1f dB\n", sizes[i], decodedFrame ? psnr(decodedFrame, src) : 0.0);
                else printf("still +%d ms %6zu bytes  PSNR %.1f dB\n", (i - MOVING + 1) * 120, sizes[i], decodedFrame ? psnr(decodedFrame, src) : 0.0);
                CVPixelBufferRelease(src);
            }
        }
        printf("moving P-frames: mean %zu, max %zu bytes (cap %d)\n", movingSum / (MOVING - 1), movingMax, cap);
        return 0;
    }
}
