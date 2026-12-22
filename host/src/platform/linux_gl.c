// Reads frames that stay in the graphics card's memory (DMA-BUF): Mutter hands a monitor's picture only that
// way while a full-screen window goes to the screen directly, without being composed. EGL is loaded at run
// time, on the card the compositor draws with (that is what its Wayland display gives).
#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <GLES2/gl2.h>
#include <GLES2/gl2ext.h>
#include <dlfcn.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "linux_gl.h"

#define GL_FUNCS(X) \
    X(PFNGLCREATESHADERPROC, CreateShader) X(PFNGLSHADERSOURCEPROC, ShaderSource) \
    X(PFNGLCOMPILESHADERPROC, CompileShader) X(PFNGLCREATEPROGRAMPROC, CreateProgram) \
    X(PFNGLATTACHSHADERPROC, AttachShader) X(PFNGLBINDATTRIBLOCATIONPROC, BindAttribLocation) \
    X(PFNGLLINKPROGRAMPROC, LinkProgram) X(PFNGLGETPROGRAMIVPROC, GetProgramiv) X(PFNGLUSEPROGRAMPROC, UseProgram) \
    X(PFNGLGENTEXTURESPROC, GenTextures) X(PFNGLBINDTEXTUREPROC, BindTexture) X(PFNGLTEXPARAMETERIPROC, TexParameteri) \
    X(PFNGLTEXIMAGE2DPROC, TexImage2D) X(PFNGLDELETETEXTURESPROC, DeleteTextures) \
    X(PFNGLGENFRAMEBUFFERSPROC, GenFramebuffers) X(PFNGLBINDFRAMEBUFFERPROC, BindFramebuffer) \
    X(PFNGLFRAMEBUFFERTEXTURE2DPROC, FramebufferTexture2D) X(PFNGLCHECKFRAMEBUFFERSTATUSPROC, CheckFramebufferStatus) \
    X(PFNGLVERTEXATTRIBPOINTERPROC, VertexAttribPointer) X(PFNGLENABLEVERTEXATTRIBARRAYPROC, EnableVertexAttribArray) \
    X(PFNGLVIEWPORTPROC, Viewport) X(PFNGLDRAWARRAYSPROC, DrawArrays) X(PFNGLREADPIXELSPROC, ReadPixels) \
    X(PFNGLPIXELSTOREIPROC, PixelStorei) X(PFNGLGETERRORPROC, GetError) \
    X(PFNGLEGLIMAGETARGETTEXTURE2DOESPROC, EGLImageTargetTexture2DOES)

static struct {
    pthread_mutex_t lock;
    int tried, ok;
    EGLDisplay dpy;
    EGLContext ctx;
    PFNEGLMAKECURRENTPROC MakeCurrent;
    PFNEGLQUERYDMABUFMODIFIERSEXTPROC QueryModifiers;
    PFNEGLCREATEIMAGEKHRPROC CreateImage;
    PFNEGLDESTROYIMAGEKHRPROC DestroyImage;
    GLuint prog, fbo, target;
    int w, h;
#define X(type, name) type name;
    GL_FUNCS(X)
#undef X
} g = { .lock = PTHREAD_MUTEX_INITIALIZER };

static GLuint shader(GLenum kind, const char *src) {
    GLuint s = g.CreateShader(kind);
    g.ShaderSource(s, 1, &src, NULL);
    g.CompileShader(s);
    return s;
}

static int setup(void) {
    void *wl = dlopen("libwayland-client.so.0", RTLD_NOW), *egl = dlopen("libEGL.so.1", RTLD_NOW);
    if (!wl || !egl) return 0;
    void *(*connect)(const char *) = (void *(*)(const char *))dlsym(wl, "wl_display_connect");
    PFNEGLGETPROCADDRESSPROC get = (PFNEGLGETPROCADDRESSPROC)dlsym(egl, "eglGetProcAddress");
    void *screen = connect ? connect(NULL) : NULL;
    if (!screen || !get) return 0;
#define E(type, name) type name = (type)dlsym(egl, #name)
    E(PFNEGLGETPLATFORMDISPLAYPROC, eglGetPlatformDisplay);
    E(PFNEGLINITIALIZEPROC, eglInitialize);
    E(PFNEGLBINDAPIPROC, eglBindAPI);
    E(PFNEGLCREATECONTEXTPROC, eglCreateContext);
    E(PFNEGLQUERYSTRINGPROC, eglQueryString);
    g.MakeCurrent = (PFNEGLMAKECURRENTPROC)dlsym(egl, "eglMakeCurrent");
    if (!eglGetPlatformDisplay || !eglInitialize || !eglBindAPI || !eglCreateContext || !eglQueryString || !g.MakeCurrent) return 0;
    g.dpy = eglGetPlatformDisplay(EGL_PLATFORM_WAYLAND_KHR, screen, NULL);
    if (g.dpy == EGL_NO_DISPLAY || !eglInitialize(g.dpy, NULL, NULL)) return 0;
    const char *ext = eglQueryString(g.dpy, EGL_EXTENSIONS);
    if (!ext || !strstr(ext, "EGL_EXT_image_dma_buf_import_modifiers") || !strstr(ext, "EGL_KHR_no_config_context") || !strstr(ext, "EGL_KHR_surfaceless_context"))
        return 0;
    g.QueryModifiers = (PFNEGLQUERYDMABUFMODIFIERSEXTPROC)get("eglQueryDmaBufModifiersEXT");
    g.CreateImage = (PFNEGLCREATEIMAGEKHRPROC)get("eglCreateImageKHR");
    g.DestroyImage = (PFNEGLDESTROYIMAGEKHRPROC)get("eglDestroyImageKHR");
#define X(type, name) if (!(g.name = (type)get("gl" #name))) return 0;
    GL_FUNCS(X)
#undef X
    if (!g.QueryModifiers || !g.CreateImage || !g.DestroyImage) return 0;
    eglBindAPI(EGL_OPENGL_ES_API);
    EGLint attr[] = { EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE };
    g.ctx = eglCreateContext(g.dpy, EGL_NO_CONFIG_KHR, EGL_NO_CONTEXT, attr);
    if (g.ctx == EGL_NO_CONTEXT || !g.MakeCurrent(g.dpy, EGL_NO_SURFACE, EGL_NO_SURFACE, g.ctx)) return 0;
    g.prog = g.CreateProgram();
    g.AttachShader(g.prog, shader(GL_VERTEX_SHADER,
        "attribute vec2 p; varying vec2 t; void main() { t = p * 0.5 + 0.5; gl_Position = vec4(p, 0.0, 1.0); }"));
    // read back as RGBA, which every driver has: with red and blue exchanged the bytes are BGRx
    g.AttachShader(g.prog, shader(GL_FRAGMENT_SHADER,
        "precision highp float; varying vec2 t; uniform sampler2D s; void main() { gl_FragColor = vec4(texture2D(s, t).bgr, 1.0); }"));
    g.BindAttribLocation(g.prog, 0, "p");
    g.LinkProgram(g.prog);
    GLint linked = 0;
    g.GetProgramiv(g.prog, GL_LINK_STATUS, &linked);
    g.GenFramebuffers(1, &g.fbo);
    g.MakeCurrent(g.dpy, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
    return linked;
}

int ipd_gl_modifiers(uint32_t fourcc, uint64_t *out, int max) {
    pthread_mutex_lock(&g.lock);
    if (!g.tried) {
        g.tried = 1;
        g.ok = setup();
        if (!g.ok) fprintf(stderr, "capture: no DMA-BUF import (EGL): full-screen windows may not be mirrored\n");
    }
    int n = 0;
    if (g.ok) {
        EGLuint64KHR mods[256];
        EGLBoolean ext_only[256];
        EGLint count = 0;
        if (g.QueryModifiers(g.dpy, fourcc, 256, mods, ext_only, &count))
            for (int i = 0; i < count && n < max; i++)
                if (!ext_only[i]) out[n++] = mods[i];
    }
    pthread_mutex_unlock(&g.lock);
    return n;
}

int ipd_gl_read(int fd, uint32_t fourcc, uint64_t modifier, int offset, int stride, int w, int h, uint8_t *dst) {
    pthread_mutex_lock(&g.lock);
    int ok = 0;
    if (!g.ok || !g.MakeCurrent(g.dpy, EGL_NO_SURFACE, EGL_NO_SURFACE, g.ctx)) goto out;
    EGLint attr[] = {
        EGL_WIDTH, w, EGL_HEIGHT, h, EGL_LINUX_DRM_FOURCC_EXT, (EGLint)fourcc,
        EGL_DMA_BUF_PLANE0_FD_EXT, fd, EGL_DMA_BUF_PLANE0_OFFSET_EXT, offset, EGL_DMA_BUF_PLANE0_PITCH_EXT, stride,
        EGL_DMA_BUF_PLANE0_MODIFIER_LO_EXT, (EGLint)(modifier & 0xffffffff),
        EGL_DMA_BUF_PLANE0_MODIFIER_HI_EXT, (EGLint)(modifier >> 32), EGL_NONE };
    EGLImageKHR img = g.CreateImage(g.dpy, EGL_NO_CONTEXT, EGL_LINUX_DMA_BUF_EXT, NULL, attr);
    if (img != EGL_NO_IMAGE_KHR) {
        while (g.GetError()) {}
        if (g.w != w || g.h != h) {
            if (g.target) g.DeleteTextures(1, &g.target);
            g.GenTextures(1, &g.target);
            g.BindTexture(GL_TEXTURE_2D, g.target);
            g.TexImage2D(GL_TEXTURE_2D, 0, GL_RGBA, w, h, 0, GL_RGBA, GL_UNSIGNED_BYTE, NULL);
            g.BindFramebuffer(GL_FRAMEBUFFER, g.fbo);
            g.FramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, g.target, 0);
            g.w = w;
            g.h = h;
        }
        GLuint tex;
        g.GenTextures(1, &tex);
        g.BindTexture(GL_TEXTURE_2D, tex);
        g.TexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST);
        g.TexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST);
        g.TexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
        g.TexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
        g.EGLImageTargetTexture2DOES(GL_TEXTURE_2D, img);
        g.BindFramebuffer(GL_FRAMEBUFFER, g.fbo);
        if (g.CheckFramebufferStatus(GL_FRAMEBUFFER) == GL_FRAMEBUFFER_COMPLETE) {
            static const GLfloat quad[] = { -1, -1, 1, -1, -1, 1, 1, 1 };
            g.Viewport(0, 0, w, h);
            g.UseProgram(g.prog);
            g.VertexAttribPointer(0, 2, GL_FLOAT, GL_FALSE, 0, quad);
            g.EnableVertexAttribArray(0);
            g.DrawArrays(GL_TRIANGLE_STRIP, 0, 4);
            g.PixelStorei(GL_PACK_ALIGNMENT, 4);
            g.ReadPixels(0, 0, w, h, GL_RGBA, GL_UNSIGNED_BYTE, dst);
            ok = g.GetError() == GL_NO_ERROR;
        }
        g.DeleteTextures(1, &tex);
        g.DestroyImage(g.dpy, img);
    }
    g.MakeCurrent(g.dpy, EGL_NO_SURFACE, EGL_NO_SURFACE, EGL_NO_CONTEXT);
out:
    pthread_mutex_unlock(&g.lock);
    return ok;
}
