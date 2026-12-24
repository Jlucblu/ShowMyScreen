// OpenH264 called directly: GStreamer's element has no long-term references. The library is loaded when it is needed, so
// the host also starts without it. Thin on purpose: what to ask for and what came out is linux_h264.rs's matter.
#include "codec_api.h"
#include "codec_ver.h"
#include <dlfcn.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

static int (*create_enc)(ISVCEncoder **);
static void (*destroy_enc)(ISVCEncoder *);

// 0: ready. The structures below are of one version: another library must not be used with them.
int ipd_oh_load(void) {
    static int state = -1;
    if (state >= 0) return state;
    state = 1;
    void *l = dlopen("libopenh264.so.8", RTLD_NOW | RTLD_LOCAL);
    if (!l) return state;
    void (*version)(OpenH264Version *) = (void (*)(OpenH264Version *))dlsym(l, "WelsGetCodecVersionEx");
    create_enc = (int (*)(ISVCEncoder **))dlsym(l, "WelsCreateSVCEncoder");
    destroy_enc = (void (*)(ISVCEncoder *))dlsym(l, "WelsDestroySVCEncoder");
    if (!version || !create_enc || !destroy_enc) return state;
    OpenH264Version v = {0};
    version(&v);
    if (v.uMajor == OPENH264_MAJOR && v.uMinor == OPENH264_MINOR) state = 0;
    return state;
}

void *ipd_oh_new(int w, int h, int fps, int kbps, int ltr_every, int threads) {
    ISVCEncoder *e = NULL;
    if (ipd_oh_load() || create_enc(&e) || !e) return NULL;
    int quiet = WELS_LOG_QUIET;
    (*e)->SetOption(e, ENCODER_OPTION_TRACE_LEVEL, &quiet);
    SEncParamExt p;
    memset(&p, 0, sizeof p);
    (*e)->GetDefaultParams(e, &p);
    p.iUsageType = CAMERA_VIDEO_REAL_TIME; // "screen content" switches long-term references off on a lossy link
    p.iPicWidth = w;
    p.iPicHeight = h;
    p.fMaxFrameRate = fps;
    p.iTargetBitrate = kbps * 1000;
    p.iMaxBitrate = UNSPECIFIED_BIT_RATE;
    // RC_BITRATE_MODE keeps to the rate more strictly, but then leaves a page that has scrolled unclean for a second
    p.iRCMode = RC_QUALITY_MODE;
    p.bEnableFrameSkip = false; // a skipped frame would be a frame the iPad waits for
    p.iMinQp = 16;
    p.iMaxQp = 36; // scrolled text stays readable
    p.iComplexityMode = HIGH_COMPLEXITY; // +0.3 ms a frame
    p.uiIntraPeriod = 0; // keyframes only when asked for
    p.eSpsPpsIdStrategy = CONSTANT_ID;
    p.iEntropyCodingModeFlag = 0; // CABAC needs the Main profile, where a decoder may hold a picture back
    p.bEnableLongTermReference = true;
    p.iLTRRefNum = 2;
    p.iLtrMarkPeriod = ltr_every;
    p.iMultipleThreadIdc = threads;
    p.bEnableDenoise = false;
    p.bEnableBackgroundDetection = false; // it leaves small changes out
    p.bEnableAdaptiveQuant = false;
    p.bEnableSceneChangeDetect = false; // it makes keyframes of its own
    p.iSpatialLayerNum = 1;
    p.iTemporalLayerNum = 1;
    SSpatialLayerConfig *l = &p.sSpatialLayers[0];
    l->iVideoWidth = w;
    l->iVideoHeight = h;
    l->fFrameRate = fps;
    l->iSpatialBitrate = p.iTargetBitrate;
    l->iMaxSpatialBitrate = UNSPECIFIED_BIT_RATE;
    l->uiProfileIdc = PRO_BASELINE;
    l->uiLevelIdc = LEVEL_UNKNOWN; // what the size and rate need
    l->sSliceArgument.uiSliceMode = threads > 1 ? SM_FIXEDSLCNUM_SLICE : SM_SINGLE_SLICE;
    l->sSliceArgument.uiSliceNum = threads;
    l->bVideoSignalTypePresent = true;
    l->uiVideoFormat = VF_UNDEF;
    l->bFullRange = false;
    l->bColorDescriptionPresent = true;
    l->uiColorPrimaries = CP_BT709;
    l->uiTransferCharacteristics = TRC_BT709;
    l->uiColorMatrix = CM_BT709;
    if ((*e)->InitializeExt(e, &p)) {
        destroy_enc(e);
        return NULL;
    }
    int fmt = videoFormatI420;
    (*e)->SetOption(e, ENCODER_OPTION_DATAFORMAT, &fmt);
    return e;
}

void ipd_oh_free(void *h) {
    ISVCEncoder *e = h;
    (*e)->Uninitialize(e);
    destroy_enc(e);
}

// Encodes one I420 picture. emit gets the NAL units (Annex B, one or more a call). 0: done.
int ipd_oh_encode(void *h, const uint8_t *const planes[3], const int stride[2], int w, int hh, int64_t ms, int key,
                  void (*emit)(void *ctx, const uint8_t *p, size_t n), void *ctx) {
    ISVCEncoder *e = h;
    // the C declaration leaves out the layer, which the function reads (-1: all)
    if (key) ((int (*)(ISVCEncoder *, bool, int))(void *)(*e)->ForceIntraFrame)(e, true, -1);
    SSourcePicture pic;
    memset(&pic, 0, sizeof pic);
    pic.iColorFormat = videoFormatI420;
    pic.iPicWidth = w;
    pic.iPicHeight = hh;
    pic.uiTimeStamp = ms;
    for (int i = 0; i < 3; i++) {
        pic.pData[i] = (unsigned char *)planes[i];
        pic.iStride[i] = stride[i ? 1 : 0];
    }
    SFrameBSInfo out;
    memset(&out, 0, sizeof out);
    if ((*e)->EncodeFrame(e, &pic, &out) != cmResultSuccess) return 1;
    if (out.eFrameType == videoFrameTypeSkip || out.eFrameType == videoFrameTypeInvalid) return 2;
    for (int i = 0; i < out.iLayerNum; i++) {
        const SLayerBSInfo *l = &out.sLayerInfo[i];
        size_t n = 0;
        for (int k = 0; k < l->iNalCount; k++) n += (size_t)l->pNalLengthInByte[k];
        emit(ctx, l->pBsBuf, n);
    }
    return 0;
}

void ipd_oh_bitrate(void *h, int kbps) {
    ISVCEncoder *e = h;
    SBitrateInfo b = {SPATIAL_LAYER_ALL, kbps * 1000};
    (*e)->SetOption(e, ENCODER_OPTION_BITRATE, &b);
}

// The long-term reference with this frame_num arrived (ok) or was lost.
void ipd_oh_marked(void *h, unsigned idr, int frame_num, int ok) {
    ISVCEncoder *e = h;
    SLTRMarkingFeedback f = {ok ? LTR_MARKING_SUCCESS : LTR_MARKING_FAILED, idr, frame_num, 0};
    (*e)->SetOption(e, ENCODER_LTR_MARKING_FEEDBACK, &f);
}

// The next frame refers only to a long-term reference that arrived. good: the newest such; last: the last frame made.
void ipd_oh_recover(void *h, unsigned idr, int good, int last) {
    ISVCEncoder *e = h;
    SLTRRecoverRequest r = {LTR_RECOVERY_REQUEST, idr, good, last, 0};
    (*e)->SetOption(e, ENCODER_LTR_RECOVERY_REQUEST, &r);
}
