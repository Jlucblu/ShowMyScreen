fn main() {
    // Monocypher: the same crypto code the iPad app uses (X25519, XChaCha20-Poly1305, BLAKE2b)
    println!("cargo:rerun-if-changed=../third_party/monocypher/monocypher.c");
    cc::Build::new()
        .file("../third_party/monocypher/monocypher.c")
        .include("../third_party/monocypher")
        .opt_level(3)
        .compile("monocypher");

    // libopus (system audio), vendored: the same code on every host and on the iPad
    println!("cargo:rerun-if-changed=../third_party/opus");
    let mut opus = cc::Build::new();
    for dir in ["src", "celt", "silk", "silk/float"] {
        for e in std::fs::read_dir(format!("../third_party/opus/{dir}")).expect("third_party/opus") {
            let p = e.unwrap().path();
            if p.extension().is_some_and(|x| x == "c") {
                opus.file(p);
            }
        }
    }
    for inc in ["include", "celt", "silk", "silk/float", "src"] {
        opus.include(format!("../third_party/opus/{inc}"));
    }
    opus.define("OPUS_BUILD", None)
        .define("USE_ALLOCA", None)
        .define("HAVE_LRINTF", None)
        .define("HAVE_LRINT", None)
        .opt_level(2)
        .warnings(false)
        .compile("opus");

    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if os == "macos" {
        println!("cargo:rerun-if-changed=src/platform/macos_shim.m");
        println!("cargo:rerun-if-changed=macos/ipd_encoder.h"); // included by the shim
        println!("cargo:rerun-if-changed=src/platform/macos_app.m");
        cc::Build::new()
            .file("src/platform/macos_shim.m")
            .file("src/platform/macos_app.m")
            .flag("-fobjc-arc")
            .flag("-mmacosx-version-min=13.0")
            .flag("-Wall")
            .flag("-Wno-unused-parameter")
            .compile("ipd_mac_shim");
        for fw in ["Foundation", "AppKit", "ApplicationServices", "ServiceManagement", "IOKit", "CoreGraphics", "ScreenCaptureKit", "CoreAudio", "VideoToolbox", "CoreMedia", "CoreVideo"] {
            println!("cargo:rustc-link-lib=framework={fw}");
        }
    }
    if os == "windows" {
        windows_manifest();
    }
    if os == "linux" {
        // GStreamer runtime libraries, linked by their versioned names (no -dev packages needed)
        // direct PipeWire capture (frames + cursor metadata): needs libpipewire-0.3-dev, libegl-dev, libgles-dev
        for f in ["linux_pw.c", "linux_gl.c", "linux_gl.h"] {
            println!("cargo:rerun-if-changed=src/platform/{f}");
        }
        let pc = std::process::Command::new("pkg-config").args(["--cflags", "libpipewire-0.3"]).output().expect("pkg-config");
        let mut b = cc::Build::new();
        b.file("src/platform/linux_pw.c").file("src/platform/linux_gl.c").opt_level(3).flag("-Wall").flag("-Wno-unused-parameter");
        for f in String::from_utf8_lossy(&pc.stdout).split_whitespace() {
            if let Some(i) = f.strip_prefix("-I") {
                b.include(i);
            } else {
                b.flag(f);
            }
        }
        b.compile("ipd_pw");
        // OpenH264: only its headers are needed, the library is loaded at run time
        println!("cargo:rerun-if-changed=src/platform/linux_h264.c");
        cc::Build::new()
            .file("src/platform/linux_h264.c")
            .include("../third_party/openh264")
            .opt_level(2)
            .flag("-std=gnu11")
            .flag("-Wall")
            .flag("-Wno-unused-parameter")
            .compile("ipd_h264");
        println!("cargo:rerun-if-changed=src/platform/linux_nvenc.c");
        cc::Build::new()
            .file("src/platform/linux_nvenc.c")
            .include("../third_party/nvenc")
            .opt_level(2)
            .flag("-std=gnu11")
            .flag("-Wall")
            .flag("-Wno-missing-braces")
            .flag("-Wno-missing-field-initializers")
            .compile("ipd_nvenc");
        println!("cargo:rustc-link-lib=pipewire-0.3");
        for lib in ["gstreamer-1.0", "gstapp-1.0", "gstvideo-1.0", "gobject-2.0", "glib-2.0"] {
            println!("cargo:rustc-link-lib=dylib:+verbatim=lib{lib}.so.0");
        }
    }
}

/// Puts windows/ipd-host.manifest into the program (and into its tests, which open the same dialogs).
fn windows_manifest() {
    use std::path::Path;
    use std::process::Command;
    println!("cargo:rerun-if-changed=windows/ipd-host.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc") {
        let path = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("windows/ipd-host.manifest");
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", path.display());
        return;
    }
    let out = std::env::var("OUT_DIR").unwrap();
    std::fs::copy("windows/ipd-host.manifest", Path::new(&out).join("ipd-host.manifest")).unwrap();
    std::fs::write(Path::new(&out).join("manifest.rc"), "1 24 \"ipd-host.manifest\"\n").unwrap(); // resource 1 of type RT_MANIFEST
    let made = ["x86_64-w64-mingw32-windres", "llvm-windres", "windres"]
        .iter()
        .any(|w| Command::new(w).args(["manifest.rc", "-O", "coff", "-o", "manifest.o"]).current_dir(&out).status().is_ok_and(|s| s.success()));
    if made {
        println!("cargo:rustc-link-arg={}", Path::new(&out).join("manifest.o").display());
    } else {
        println!("cargo:warning=no windres: the program will ask about pairing in the terminal, not in a window");
    }
}
