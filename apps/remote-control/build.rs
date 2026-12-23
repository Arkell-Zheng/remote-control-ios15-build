// Compile one private shim per FFmpeg ABI; the desktop loads a complete triplet at runtime.
fn linux_ffmpeg() {
    println!("cargo:rerun-if-changed=src/linux/ffmpeg.c");
    println!("cargo:rerun-if-changed=src/linux/ffmpeg_dispatch.c");
    println!("cargo:rerun-if-changed=vendor/ffmpeg-headers");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let mut archive = cc::Build::new();
    for (major, version) in [(58, "4.1"), (59, "5.1"), (60, "6.0"), (61, "7.0"), (62, "8.0")] {
        let prefix = format!("rc_ff{major}_");
        let objects = cc::Build::new()
            .flag("-isystem").flag(format!("vendor/ffmpeg-headers/{version}"))
            .define("RC_FF_PREFIX", prefix.as_str())
            .file("src/linux/ffmpeg.c")
            .compile_intermediates();
        // cc derives the object name from the source path, identical on every pass.
        let object = out.join(format!("rc_ff{major}.o"));
        std::fs::rename(&objects[0], &object).expect("saving FFmpeg ABI object");
        archive.object(object);
    }
    archive.file("src/linux/ffmpeg_dispatch.c").compile("rc_ffmpeg");
    println!("cargo:rustc-link-lib=dl");
}

fn main() {
    println!("cargo:rustc-check-cfg=cfg(win_mac_desktop)");
    println!("cargo:rustc-check-cfg=cfg(linux_desktop)");
    println!("cargo:rustc-check-cfg=cfg(has_local_stress)");
    println!("cargo:rustc-check-cfg=cfg(has_local_weak_net)");
    for (cfg, file) in [
        ("has_local_stress", "../../tools/stress/fullstack_stress_tests.rs"),
        ("has_local_weak_net", "../../tools/stress/weak_net_tests.rs"),
    ] {
        println!("cargo:rerun-if-changed={file}");
        if std::path::Path::new(file).is_file() {
            println!("cargo:rustc-cfg={cfg}");
        }
    }
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap();
    if std::env::var_os("CARGO_FEATURE_DESKTOP").is_some() {
        match os.as_str() {
            "linux" => {
                println!("cargo:rustc-cfg=linux_desktop");
                linux_ffmpeg();
            }
            "windows" | "macos" => println!("cargo:rustc-cfg=win_mac_desktop"),
            _ => {}
        }
    }
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-env-changed=RC_BUILD_VERSION");
    let version = std::env::var("RC_BUILD_VERSION")
        .ok()
        .map(|s| s.trim().trim_start_matches('v').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
    println!("cargo:rustc-env=RC_APP_VERSION={version}");
    // The icon and version resource are for the Windows exe only.
    if os != "windows" {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    // Id 1: the windows load it by this id (theme::icon).
    res.set_icon_with_id("assets/icon.ico", "1");
    res.set("ProductVersion", &version);
    res.set("FileVersion", &version);
    res.compile().expect("compiling the icon resource");
}
