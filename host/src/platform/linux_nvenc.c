// NVENC called directly: GStreamer's nvh264enc has no long-term references. The driver's libraries are loaded when they are
// needed, so the host also starts without them. Pictures go in from the computer's memory (I420). What to refer to is
// linux_nvenc.rs's matter.
#include "nvEncodeAPI.h"
#include <dlfcn.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

// the little of CUDA that is needed: NVENC on Linux wants a CUDA context
typedef void *CUcontext;
static int (*cu_init)(unsigned);
static int (*cu_device)(int *, int);
static int (*cu_create)(CUcontext *, unsigned, int);
static int (*cu_pop)(CUcontext *);
static int (*cu_destroy)(CUcontext);
#define CU_CTX_SCHED_BLOCKING_SYNC 4

static NV_ENCODE_API_FUNCTION_LIST nv = {NV_ENCODE_API_FUNCTION_LIST_VER};

// 0: the driver is there and knows this version of the interface.
int ipd_nv_load(void) {
    static int state = -1;
    if (state >= 0) return state;
    state = 1;
    void *c = dlopen("libcuda.so.1", RTLD_NOW | RTLD_LOCAL), *e = dlopen("libnvidia-encode.so.1", RTLD_NOW | RTLD_LOCAL);
    if (!c || !e) return state;
    cu_init = (int (*)(unsigned))dlsym(c, "cuInit");
    cu_device = (int (*)(int *, int))dlsym(c, "cuDeviceGet");
    cu_create = (int (*)(CUcontext *, unsigned, int))dlsym(c, "cuCtxCreate_v2");
    cu_pop = (int (*)(CUcontext *))dlsym(c, "cuCtxPopCurrent_v2");
    cu_destroy = (int (*)(CUcontext))dlsym(c, "cuCtxDestroy_v2");
    NVENCSTATUS (*version)(uint32_t *) = (NVENCSTATUS(*)(uint32_t *))dlsym(e, "NvEncodeAPIGetMaxSupportedVersion");
    NVENCSTATUS (*create)(NV_ENCODE_API_FUNCTION_LIST *) = (NVENCSTATUS(*)(NV_ENCODE_API_FUNCTION_LIST *))dlsym(e, "NvEncodeAPICreateInstance");
    if (!cu_init || !cu_device || !cu_create || !cu_pop || !cu_destroy || !version || !create) return state;
    uint32_t v = 0;
    if (version(&v) || v < ((NVENCAPI_MAJOR_VERSION << 4) | NVENCAPI_MINOR_VERSION)) return state;
    if (cu_init(0) || create(&nv)) return state;
    state = 0;
    return state;
}

typedef struct {
    CUcontext cu;
    int own; // cu goes with it
    void *enc;
    NV_ENC_INPUT_PTR in;
    NV_ENC_OUTPUT_PTR out;
    NV_ENC_INITIALIZE_PARAMS init;
    NV_ENC_CONFIG cfg;
    int w, h;
    uint32_t n;
} Nv;

void ipd_nv_free(void *p) {
    Nv *s = p;
    if (s->enc) {
        if (s->in) nv.nvEncDestroyInputBuffer(s->enc, s->in);
        if (s->out) nv.nvEncDestroyBitstreamBuffer(s->enc, s->out);
        nv.nvEncDestroyEncoder(s->enc);
    }
    if (s->own) cu_destroy(s->cu);
    free(s);
}

static void rate(Nv *s, int kbps) {
    s->cfg.rcParams.averageBitRate = (uint32_t)kbps * 1000;
    s->cfg.rcParams.vbvBufferSize = (uint32_t)kbps * 500;
}

static int cap(Nv *s, NV_ENC_CAPS what) {
    NV_ENC_CAPS_PARAM c = {NV_ENC_CAPS_PARAM_VER};
    c.capsToQuery = what;
    int v = 0;
    return nv.nvEncGetEncodeCaps(s->enc, NV_ENC_CODEC_H264_GUID, &c, &v) ? 0 : v;
}

// with: another encoder, which outlives this one, to share the CUDA context of (NULL: one of its own); that takes 50 instead of
// 110-190 ms, and 60 instead of 165 MB of the card's memory.
void *ipd_nv_new(void *with, int w, int h, int fps, int kbps) {
    int dev;
    if (ipd_nv_load() || cu_device(&dev, 0)) return NULL;
    Nv *s = calloc(1, sizeof *s);
    s->w = w;
    s->h = h;
    if (with) {
        s->cu = ((Nv *)with)->cu;
    } else {
        CUcontext was;
        if (cu_create(&s->cu, CU_CTX_SCHED_BLOCKING_SYNC, dev)) goto fail;
        s->own = 1;
        cu_pop(&was); // NVENC makes it current itself
    }
    NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS o = {NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS_VER};
    o.device = s->cu;
    o.deviceType = NV_ENC_DEVICE_TYPE_CUDA;
    o.apiVersion = NVENCAPI_VERSION;
    NVENCSTATUS st = nv.nvEncOpenEncodeSessionEx(&o, &s->enc);
    if (st) {
        // 21 (incompatible client key) is what the driver says over its limit: 12 encoders on the computer (595.112)
        fprintf(stderr, "NVENC: no encoder, error %d\n", (int)st);
        goto fail;
    }
    if (cap(s, NV_ENC_CAPS_NUM_MAX_LTR_FRAMES) < 2) goto fail;
    NV_ENC_PRESET_CONFIG pc = {NV_ENC_PRESET_CONFIG_VER, {NV_ENC_CONFIG_VER}};
    if (nv.nvEncGetEncodePresetConfigEx(s->enc, NV_ENC_CODEC_H264_GUID, NV_ENC_PRESET_P1_GUID, NV_ENC_TUNING_INFO_ULTRA_LOW_LATENCY, &pc)) goto fail;
    s->cfg = pc.presetCfg;
    s->cfg.version = NV_ENC_CONFIG_VER;
    s->cfg.profileGUID = NV_ENC_H264_PROFILE_HIGH_GUID;
    s->cfg.gopLength = NVENC_INFINITE_GOPLENGTH; // keyframes only when asked for
    s->cfg.frameIntervalP = 1;
    NV_ENC_RC_PARAMS *rc = &s->cfg.rcParams;
    rc->rateControlMode = NV_ENC_PARAMS_RC_VBR;
    rc->maxBitRate = 0;
    rc->zeroReorderDelay = 1;
    rc->enableMinQP = 1;
    rc->minQP.qpInterP = rc->minQP.qpInterB = rc->minQP.qpIntra = 22;
    rate(s, kbps);
    NV_ENC_CONFIG_H264 *c = &s->cfg.encodeCodecConfig.h264Config;
    c->idrPeriod = NVENC_INFINITE_GOPLENGTH;
    c->repeatSPSPPS = 1;
    c->level = NV_ENC_LEVEL_AUTOSELECT;
    c->chromaFormatIDC = 1;
    c->maxNumRefFrames = 4;
    c->numRefL0 = NV_ENC_NUM_REF_FRAMES_1;
    c->enableLTR = 1;
    c->ltrTrustMode = 0;
    c->ltrNumFrames = 2;
    NV_ENC_CONFIG_H264_VUI_PARAMETERS *vui = &c->h264VUIParameters;
    vui->bitstreamRestrictionFlag = 1; // no reordering: the decoder shows each picture at once
    vui->videoSignalTypePresentFlag = 1;
    vui->videoFormat = 5;
    vui->videoFullRangeFlag = 0;
    vui->colourDescriptionPresentFlag = 1;
    vui->colourPrimaries = NV_ENC_VUI_COLOR_PRIMARIES_BT709;
    vui->transferCharacteristics = NV_ENC_VUI_TRANSFER_CHARACTERISTIC_BT709;
    vui->colourMatrix = NV_ENC_VUI_MATRIX_COEFFS_BT709;
    s->init = (NV_ENC_INITIALIZE_PARAMS){NV_ENC_INITIALIZE_PARAMS_VER};
    s->init.encodeGUID = NV_ENC_CODEC_H264_GUID;
    s->init.presetGUID = NV_ENC_PRESET_P1_GUID;
    s->init.tuningInfo = NV_ENC_TUNING_INFO_ULTRA_LOW_LATENCY;
    s->init.encodeWidth = s->init.maxEncodeWidth = s->init.darWidth = (uint32_t)w;
    s->init.encodeHeight = s->init.maxEncodeHeight = s->init.darHeight = (uint32_t)h;
    s->init.frameRateNum = (uint32_t)fps;
    s->init.frameRateDen = 1;
    s->init.enablePTD = 1;
    s->init.encodeConfig = &s->cfg;
    st = nv.nvEncInitializeEncoder(s->enc, &s->init);
    if (st) {
        // (the driver's own words are often empty)
        fprintf(stderr, "NVENC: %dx%d does not start, error %d %s\n", w, h, (int)st, nv.nvEncGetLastErrorString(s->enc));
        goto fail;
    }
    NV_ENC_CREATE_INPUT_BUFFER in = {NV_ENC_CREATE_INPUT_BUFFER_VER};
    in.width = (uint32_t)w;
    in.height = (uint32_t)h;
    in.bufferFmt = NV_ENC_BUFFER_FORMAT_IYUV;
    NV_ENC_CREATE_BITSTREAM_BUFFER out = {NV_ENC_CREATE_BITSTREAM_BUFFER_VER};
    if (nv.nvEncCreateInputBuffer(s->enc, &in)) goto fail;
    s->in = in.inputBuffer;
    if (nv.nvEncCreateBitstreamBuffer(s->enc, &out)) goto fail;
    s->out = out.bitstreamBuffer;
    return s;
fail:
    ipd_nv_free(s);
    return NULL;
}

// Encodes one I420 picture. mark: keep it as long-term reference 0 or 1 (-1: no); use: refer only to that one (-1: free).
// emit gets the NAL units (Annex B). 0: a P-frame, 1: a keyframe, -1: failed.
int ipd_nv_encode(void *p, const uint8_t *const planes[3], const int stride[2], int key, int mark, int use,
                  void (*emit)(void *ctx, const uint8_t *p, size_t n), void *ctx) {
    Nv *s = p;
    NV_ENC_LOCK_INPUT_BUFFER l = {NV_ENC_LOCK_INPUT_BUFFER_VER};
    l.inputBuffer = s->in;
    if (nv.nvEncLockInputBuffer(s->enc, &l)) return -1;
    uint8_t *d = l.bufferDataPtr;
    for (int i = 0; i < 3; i++) {
        int pitch = (int)l.pitch / (i ? 2 : 1), w = i ? s->w / 2 : s->w, h = i ? s->h / 2 : s->h, st = stride[i ? 1 : 0];
        for (int y = 0; y < h; y++, d += pitch) memcpy(d, planes[i] + (size_t)y * (size_t)st, (size_t)w);
    }
    nv.nvEncUnlockInputBuffer(s->enc, s->in);
    NV_ENC_PIC_PARAMS pic = {NV_ENC_PIC_PARAMS_VER};
    pic.inputWidth = (uint32_t)s->w;
    pic.inputHeight = (uint32_t)s->h;
    pic.inputPitch = l.pitch;
    pic.inputBuffer = s->in;
    pic.outputBitstream = s->out;
    pic.bufferFmt = NV_ENC_BUFFER_FORMAT_IYUV;
    pic.pictureStruct = NV_ENC_PIC_STRUCT_FRAME;
    pic.inputTimeStamp = pic.frameIdx = s->n++;
    if (key) pic.encodePicFlags = NV_ENC_PIC_FLAG_FORCEIDR | NV_ENC_PIC_FLAG_OUTPUT_SPSPPS;
    NV_ENC_PIC_PARAMS_H264 *c = &pic.codecPicParams.h264PicParams;
    if (mark >= 0) {
        c->ltrMarkFrame = 1;
        c->ltrMarkFrameIdx = (uint32_t)mark;
    }
    if (use >= 0) {
        c->ltrUseFrames = 1;
        c->ltrUseFrameBitmap = 1u << use;
    }
    if (nv.nvEncEncodePicture(s->enc, &pic)) return -1;
    NV_ENC_LOCK_BITSTREAM b = {NV_ENC_LOCK_BITSTREAM_VER};
    b.outputBitstream = s->out;
    if (nv.nvEncLockBitstream(s->enc, &b)) return -1;
    emit(ctx, b.bitstreamBufferPtr, b.bitstreamSizeInBytes);
    int idr = b.pictureType == NV_ENC_PIC_TYPE_IDR;
    nv.nvEncUnlockBitstream(s->enc, s->out);
    return idr;
}

void ipd_nv_bitrate(void *p, int kbps) {
    Nv *s = p;
    rate(s, kbps);
    NV_ENC_RECONFIGURE_PARAMS r = {NV_ENC_RECONFIGURE_PARAMS_VER};
    r.reInitEncodeParams = s->init;
    if (nv.nvEncReconfigureEncoder(s->enc, &r)) fprintf(stderr, "NVENC: the bitrate stays: %s\n", nv.nvEncGetLastErrorString(s->enc));
}
