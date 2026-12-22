// H.264 encoder settings shared by the host (src/platform/macos_shim.m) and the tools here
// (stream_sample.m, ltr_check.m), so the tools measure the stream the host really sends.
#pragma once
#import <Foundation/Foundation.h>
#import <VideoToolbox/VideoToolbox.h>

static inline BOOL ipdSetProp(VTCompressionSessionRef s, CFStringRef key, CFTypeRef value) {
    OSStatus st = VTSessionSetProperty(s, key, value);
    if (st != noErr) fprintf(stderr, "VideoToolbox: property %s rejected (%d)\n", [(__bridge NSString *)key UTF8String], (int)st);
    return st == noErr;
}

static inline void ipdSetBitrate(VTCompressionSessionRef e, uint32_t kbps) {
    ipdSetProp(e, kVTCompressionPropertyKey_AverageBitRate, (__bridge CFTypeRef)@(kbps * 1000));
    ipdSetProp(e, kVTCompressionPropertyKey_DataRateLimits, (__bridge CFTypeRef)@[@(kbps * 1000 / 8 * 3 / 2), @1]);
}

// R4 028: a keyframe the host asks for is made coarser (its lowest QP raised), the frames after it refine
// the picture as usual. Measured on the iPad 4 (decode-bench, 1664x1248, 2026-12-22): keyframes 276 -> 156 KB,
// decoded in 19.5 ms instead of 30.5 (P-frames 14.5 ms, unchanged); 26 gave 22 ms, 34 gave 17 ms. A shorter
// rate window (DataRateLimits) changed nothing: the low-latency rate control does not apply it to keyframes.
enum { IPD_KEY_MIN_QP = 30 };

// The floor on (just before a keyframe) or off again (0: the encoder's own choice).
static inline void ipdKeyFloor(VTCompressionSessionRef e, BOOL on) {
    if (@available(macOS 13.0, *)) {
        VTSessionSetProperty(e, kVTCompressionPropertyKey_MinAllowedFrameQP, (__bridge CFTypeRef)@(on ? IPD_KEY_MIN_QP : 0));
    }
}

static inline BOOL ipdConfigureEncoder(VTCompressionSessionRef e, uint32_t fps, uint32_t kbps, BOOL lowLatency) {
    ipdSetProp(e, kVTCompressionPropertyKey_RealTime, kCFBooleanTrue);
    ipdSetProp(e, kVTCompressionPropertyKey_ProfileLevel,
            lowLatency ? kVTProfileLevel_H264_ConstrainedHigh_AutoLevel : kVTProfileLevel_H264_High_AutoLevel);
    ipdSetProp(e, kVTCompressionPropertyKey_AllowFrameReordering, kCFBooleanFalse);
    ipdSetProp(e, kVTCompressionPropertyKey_MaxKeyFrameInterval, (__bridge CFTypeRef)@(fps * 60));
    ipdSetProp(e, kVTCompressionPropertyKey_ExpectedFrameRate, (__bridge CFTypeRef)@(fps));
    ipdSetBitrate(e, kbps);
    if (!lowLatency) {
        ipdSetProp(e, kVTCompressionPropertyKey_MaxFrameDelayCount, (__bridge CFTypeRef)@0);
        return NO;
    }
    if (@available(macOS 12.0, *)) {
        return VTSessionSetProperty(e, kVTCompressionPropertyKey_EnableLTR, kCFBooleanTrue) == noErr;
    }
    return NO;
}
