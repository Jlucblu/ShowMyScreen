// Writes a sample of the host's video for decode-bench (client/tools/decode_bench.m): 10 s of a synthetic
// desktop (scrolling text, a moving window, a full-screen change every 2.5 s) encoded the way the host
// encodes (VideoToolbox, low-latency rate control, Constrained High, no reordering, LTR).
// Run: host/macos/stream-sample.sh [kbit/s] [out] [WxH] [window s]
// window: the rate limit's window in seconds instead of the host's (R4 028: it turned out to change nothing)
// A fifth argument: the keyframes' lowest QP instead of the host's IPD_KEY_MIN_QP (0: none, as before R4 028)
// BUSY=n in the environment adds moving noise of ±n to every pixel, so that the stream really fills its
// bitrate (the desktop alone stays far below 20 Mbit/s at any setting).
// File: "IPDS" · u16 width · u16 height · u16 len · SPS · u16 len · PPS · then per frame u32 len · u8 key · AVCC
#import <Foundation/Foundation.h>
#include "ipd_encoder.h"
#import <CoreMedia/CoreMedia.h>
#import <CoreText/CoreText.h>

enum { FPS = 60, N = 600 };
static int W = 1664, H = 1248; // the host's stream size on the iPad 4; a third argument WxH overrides
static FILE *out;
static int written;
static BOOL failed;

static BOOL put16(uint16_t v) {
    uint8_t b[2] = {v >> 8, v & 255};
    return fwrite(b, 1, sizeof(b), out) == sizeof(b);
}

static size_t keySizes[N], pSizes[N];
static int nKey, nP;

static BOOL writeFrame(CMSampleBufferRef sb) {
    CFArrayRef atts = CMSampleBufferGetSampleAttachmentsArray(sb, false);
    CFDictionaryRef a = atts && CFArrayGetCount(atts) ? CFArrayGetValueAtIndex(atts, 0) : NULL;
    BOOL key = !(a && CFDictionaryContainsKey(a, kCMSampleAttachmentKey_NotSync));
    if (!written) {
        CMFormatDescriptionRef fd = CMSampleBufferGetFormatDescription(sb);
        const uint8_t *sps, *pps; size_t sl, pl;
        if (!fd || CMVideoFormatDescriptionGetH264ParameterSetAtIndex(fd, 0, &sps, &sl, NULL, NULL) ||
            CMVideoFormatDescriptionGetH264ParameterSetAtIndex(fd, 1, &pps, &pl, NULL, NULL)) return NO;
        if (fwrite("IPDS", 1, 4, out) != 4 || !put16(W) || !put16(H) ||
            !put16(sl) || fwrite(sps, 1, sl, out) != sl ||
            !put16(pl) || fwrite(pps, 1, pl, out) != pl) return NO;
    }
    CMBlockBufferRef bb = CMSampleBufferGetDataBuffer(sb);
    size_t len = bb ? CMBlockBufferGetDataLength(bb) : 0;
    if (!len || len > UINT32_MAX) return NO;
    if (key) keySizes[nKey++] = len; else pSizes[nP++] = len;
    uint8_t *data = malloc(len);
    uint8_t header[5] = {len >> 24, len >> 16, len >> 8, len, key};
    BOOL ok = data && CMBlockBufferCopyDataBytes(bb, 0, len, data) == noErr &&
              fwrite(header, 1, sizeof(header), out) == sizeof(header) &&
              fwrite(data, 1, len, out) == len && fflush(out) == 0;
    free(data);
    return ok;
}

static void encoded(void *ref, void *frameRef, OSStatus st, VTEncodeInfoFlags f, CMSampleBufferRef sb) {
    if (failed) return;
    if (st != noErr || !sb) {
        fprintf(stderr, "encode %d failed: %d\n", written, (int)st);
        failed = YES;
    } else if (!writeFrame(sb)) {
        fprintf(stderr, "failed to write frame %d\n", written);
        failed = YES;
    } else {
        written++;
    }
}

static void draw(CGContextRef c, int i) {
    BOOL dark = (i / 150) % 2; // a full-screen change every 2.5 s (a theme switch, a new app in front)
    CGFloat bg = dark ? 0.12 : 0.93, fg = dark ? 0.9 : 0.1;
    CGContextSetRGBFillColor(c, bg, bg, bg + 0.03, 1);
    CGContextFillRect(c, CGRectMake(0, 0, W, H));
    // a window with scrolling text (text is what a desktop mostly is)
    CGRect win = CGRectMake(120 + (i % 300), 80, 1100, 1000);
    CGContextSetRGBFillColor(c, dark ? 0.18 : 1, dark ? 0.18 : 1, dark ? 0.2 : 1, 1);
    CGContextFillRect(c, win);
    CGContextSetRGBFillColor(c, 0.3, 0.5, 0.9, 1);
    CGContextFillRect(c, CGRectMake(win.origin.x, win.origin.y + win.size.height - 40, win.size.width, 40));
    CTFontRef font = CTFontCreateWithName(CFSTR("Menlo"), 20, NULL);
    CGColorRef col = CGColorCreateGenericRGB(fg, fg, fg, 1);
    NSDictionary *attr = @{(id)kCTFontAttributeName: (__bridge id)font, (id)kCTForegroundColorAttributeName: (__bridge id)col};
    CGContextSaveGState(c);
    CGContextClipToRect(c, CGRectInset(win, 10, 45));
    int scroll = i * 3;
    for (int l = 0; l < 45; l++) {
        int line = l + scroll / 24;
        NSString *s = [NSString stringWithFormat:@"%5d  let frame_%d = encode(capture(display), bitrate: %d); // latency %d.%d ms", line, line % 97, (line * 37) % 9000, line % 30, line % 10];
        CFAttributedStringRef as = CFAttributedStringCreate(NULL, (__bridge CFStringRef)s, (__bridge CFDictionaryRef)attr);
        CTLineRef tl = CTLineCreateWithAttributedString(as);
        CGContextSetTextPosition(c, win.origin.x + 20, win.origin.y + win.size.height - 70 - l * 24 + scroll % 24);
        CTLineDraw(tl, c);
        CFRelease(tl); CFRelease(as);
    }
    CGContextRestoreGState(c);
    CGColorRelease(col);
    CFRelease(font);
    // the pointer
    CGContextSetRGBFillColor(c, 1, 0.2, 0.2, 1);
    CGContextFillEllipseInRect(c, CGRectMake(200 + (i * 11) % 1300, 300 + (i * 5) % 700, 24, 24));
}

// Noise that differs in every frame: nothing for the encoder to predict, the rate control sets the detail.
static void addNoise(uint8_t *base, size_t stride, int amp) {
    static uint32_t x = 2463534242u;
    for (int row = 0; row < H; row++) {
        uint8_t *p = base + row * stride;
        for (int col = 0; col < W; col++, p += 4) {
            x ^= x << 13; x ^= x >> 17; x ^= x << 5;
            int d = (int)(x % (uint32_t)(2 * amp + 1)) - amp;
            for (int k = 0; k < 3; k++) { int v = p[k] + d; p[k] = v < 0 ? 0 : v > 255 ? 255 : v; }
        }
    }
}

int main(int argc, char **argv) {
    @autoreleasepool {
        int kbps = argc > 1 ? atoi(argv[1]) : 8000;
        int busy = getenv("BUSY") ? atoi(getenv("BUSY")) : 0;
        if (argc > 3) sscanf(argv[3], "%dx%d", &W, &H);
        NSDictionary *spec = @{(__bridge NSString *)kVTVideoEncoderSpecification_EnableLowLatencyRateControl: @YES};
        VTCompressionSessionRef e;
        OSStatus st = VTCompressionSessionCreate(NULL, W, H, kCMVideoCodecType_H264, (__bridge CFDictionaryRef)spec, NULL, NULL, encoded, NULL, &e);
        if (st) { fprintf(stderr, "VTCompressionSessionCreate %d\n", (int)st); return 1; }
        out = fopen(argc > 2 ? argv[2] : "sample.ipds", "wb");
        if (!out) { perror("open"); return 1; }
        ipdConfigureEncoder(e, FPS, kbps, YES);
        if (argc > 4) { // try another rate window: the same 1.5x headroom over a shorter time
            double w = atof(argv[4]);
            ipdSetProp(e, kVTCompressionPropertyKey_DataRateLimits, (__bridge CFTypeRef)@[@((long)(kbps * 1000 / 8 * 1.5 * w)), @(w)]);
        }
        CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
        for (int i = 0; i < N; i++) {
            CVPixelBufferRef pb;
            NSDictionary *attrs = @{(id)kCVPixelBufferIOSurfacePropertiesKey: @{}};
            // We draw in BGRA. The host uses the pixel format supplied by ScreenCaptureKit.
            CVPixelBufferCreate(NULL, W, H, kCVPixelFormatType_32BGRA, (__bridge CFDictionaryRef)attrs, &pb);
            CVPixelBufferLockBaseAddress(pb, 0);
            CGContextRef c = CGBitmapContextCreate(CVPixelBufferGetBaseAddress(pb), W, H, 8, CVPixelBufferGetBytesPerRow(pb), cs,
                                                   kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little);
            CGContextScaleCTM(c, W / 1664.0, H / 1248.0); // the same picture at every size
            draw(c, i);
            CGContextRelease(c);
            if (busy > 0) addNoise(CVPixelBufferGetBaseAddress(pb), CVPixelBufferGetBytesPerRow(pb), busy);
            CVPixelBufferUnlockBaseAddress(pb, 0);
            // as the host: a forced keyframe with its floor (ipdKeyFloor), the frame after it without; a fifth
            // argument tries another QP for the floor (0: none)
            if (i % 150 == 0 || i % 150 == 1) {
                BOOL key = i % 150 == 0;
                if (argc > 5) ipdSetProp(e, kVTCompressionPropertyKey_MinAllowedFrameQP, (__bridge CFTypeRef)@(key ? atoi(argv[5]) : 0));
                else ipdKeyFloor(e, key);
            }
            NSDictionary *props = i % 150 == 0 ? @{(id)kVTEncodeFrameOptionKey_ForceKeyFrame: @YES} : nil; // as after a loss / a request
            st = VTCompressionSessionEncodeFrame(e, pb, CMTimeMake(i, FPS), CMTimeMake(1, FPS), (__bridge CFDictionaryRef)props, NULL, NULL);
            CVPixelBufferRelease(pb);
            if (st) { fprintf(stderr, "EncodeFrame %d failed: %d\n", i, (int)st); break; }
            st = VTCompressionSessionCompleteFrames(e, CMTimeMake(i, FPS)); // one at a time, like the host
            if (st) { fprintf(stderr, "CompleteFrames %d failed: %d\n", i, (int)st); break; }
            if (failed) break;
        }
        VTCompressionSessionInvalidate(e);
        CFRelease(e);
        CGColorSpaceRelease(cs);
        long size = ftell(out);
        if (fclose(out)) { perror("close"); failed = YES; }
        double mbps = written ? size * 8.0 * FPS / written / 1e6 : 0;
        printf("%d frames, %.1f Mbit/s average\n", written, mbps);
        size_t kmax = 0, ksum = 0, pmax = 0;
        for (int k = 0; k < nKey; k++) { ksum += keySizes[k]; if (keySizes[k] > kmax) kmax = keySizes[k]; }
        for (int k = 0; k < nP; k++) if (pSizes[k] > pmax) pmax = pSizes[k];
        if (nKey) printf("keyframes: %d, mean %zu KB, max %zu KB; P-frames max %zu KB\n", nKey, ksum / nKey / 1024, kmax / 1024, pmax / 1024);
        return st || failed || written != N ? 1 : 0;
    }
}
