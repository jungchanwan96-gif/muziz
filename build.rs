// Embed the app icon into the Windows executable (Explorer, taskbar, shortcuts).
fn main() {
    println!("cargo:rerun-if-changed=assets/icon/icon.ico");
    theme_covers();
    theme_presets();
    locales();
    lastfm_key();
    build_info();
    // Recognize song's Core Audio tap is macOS 14.2 on: weakly, so the app still starts on
    // older macOS, which it checks before tapping.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg=-Wl,-weak_framework,CoreAudio");
        // Link Clang's compiler-rt (`libclang_rt.osx.a`, universal arm64+x86_64) so Objective-C
        // `@available(...)` runtime checks (`___isPlatformVersionAtLeast`) inside `ggml-metal`
        // resolve cleanly even when rustc passes `-nodefaultlibs` during cross-compilation.
        if let Ok(out) = std::process::Command::new("clang").arg("--print-resource-dir").output()
            && out.status.success()
        {
            let dir = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            let darwin_lib = std::path::PathBuf::from(dir).join("lib").join("darwin");
            if darwin_lib.join("libclang_rt.osx.a").is_file() {
                println!("cargo:rustc-link-search=native={}", darwin_lib.display());
                println!("cargo:rustc-link-lib=static=clang_rt.osx");
            }
        }
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            // Export `RTSSHooksCompatibility` from the executable so RTSS can read it.
            println!("cargo:rustc-link-arg=/EXPORT:RTSSHooksCompatibility,DATA");
        }
        winresource::WindowsResource::new()
            .set_icon("assets/icon/icon.ico")
            .set_manifest(MANIFEST)
            .compile()
            .expect("failed to embed Windows icon");
    }
}

// The segment heap returns freed memory to the OS far more readily than the default
// NT heap, which keeps the resident footprint down after bursts (images, JSON).
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <heapType xmlns="http://schemas.microsoft.com/SMI/2020/WindowsSettings">SegmentHeap</heapType>
    </windowsSettings>
  </application>
</assembly>
"#;

// The Last.fm API key and secret, from YTM_LASTFM_API_KEY and YTM_LASTFM_API_SECRET
// (GitHub secrets in release builds). They're XORed with random bytes made for this
// build, so neither is a plain string in the binary; src/lastfm.rs unmasks them. A
// build without them gets `None`, and Last.fm is off.
fn lastfm_key() {
    use std::hash::{BuildHasher, RandomState};
    println!("cargo:rerun-if-env-changed=YTM_LASTFM_API_KEY");
    println!("cargo:rerun-if-env-changed=YTM_LASTFM_API_SECRET");
    let var = |name| std::env::var(name).map(|v| v.trim().to_owned()).unwrap_or_default();
    let (key, secret) = (var("YTM_LASTFM_API_KEY"), var("YTM_LASTFM_API_SECRET"));
    let out = if key.is_empty() || secret.is_empty() {
        "None".to_owned()
    } else {
        // RandomState is seeded from the OS, so each build has its own pad.
        let seed = RandomState::new();
        let plain = format!("{key}\n{secret}").into_bytes();
        let pad: Vec<u8> = (0..plain.len()).map(|i| seed.hash_one(i) as u8).collect();
        let masked: Vec<u8> = plain.iter().zip(&pad).map(|(a, b)| a ^ b).collect();
        format!("Some((&{masked:?}, &{pad:?}))")
    };
    std::fs::write(std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("lastfm_key.rs"), out).unwrap();
}

// Embed every theme (assets/themes/presets/<id>.json) as a table of id and text.
fn theme_presets() {
    let dir = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets/themes/presets");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut entries: Vec<_> = std::fs::read_dir(&dir)
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect())
        .unwrap_or_default();
    entries.sort();
    let mut out = String::from("&[\n");
    for p in entries {
        println!("cargo:rerun-if-changed={}", p.display());
        let id = p.file_stem().unwrap().to_string_lossy();
        out += &format!("    ({id:?}, include_str!({:?})),\n", p.display().to_string());
    }
    out += "]\n";
    std::fs::write(std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("theme_presets.rs"), out).unwrap();
}

// Embed every theme preset's cover thumbnail (assets/themes/covers/<id>.jpg) as a
// table the settings page looks up by preset id.
fn theme_covers() {
    let dir = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets/themes/covers");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut entries: Vec<_> = std::fs::read_dir(&dir)
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "jpg")).collect())
        .unwrap_or_default();
    entries.sort();
    let mut out = String::from("&[\n");
    for p in entries {
        let id = p.file_stem().unwrap().to_string_lossy();
        out += &format!("    ({id:?}, include_bytes!({:?}).as_slice()),\n", p.display().to_string());
    }
    out += "]\n";
    std::fs::write(std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("theme_covers.rs"), out).unwrap();
}

// Embed every language's files (locales/<lang>/*.ftl) as a table of language and texts.
// src/i18n.rs reads only the ones a run shows.
fn locales() {
    let dir = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("locales");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut langs: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()).collect();
    langs.sort();
    let mut out = String::from("&[\n");
    for lang in langs {
        println!("cargo:rerun-if-changed={}", lang.display());
        let mut files: Vec<_> = std::fs::read_dir(&lang).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "ftl")).collect();
        files.sort();
        out += &format!("    ({:?}, &[\n", lang.file_name().unwrap().to_string_lossy());
        for p in files {
            println!("cargo:rerun-if-changed={}", p.display());
            out += &format!("        include_str!({:?}),\n", p.display().to_string());
        }
        out += "    ]),\n";
    }
    out += "]\n";
    std::fs::write(std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("locales.rs"), out).unwrap();
}

fn watch_tree(dir: &std::path::Path) {
    println!("cargo:rerun-if-changed={}", dir.display());
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.filter_map(|e| e.ok()) {
            let p = entry.path();
            if p.is_dir() {
                watch_tree(&p);
            } else {
                println!("cargo:rerun-if-changed={}", p.display());
            }
        }
    }
}

fn command_output(cmd: &str, args: &[&str]) -> Option<String> {
    std::process::Command::new(cmd)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|s| !s.is_empty())
}

// Automatically embed current build number, build timestamp, and target platform so every
// new build reflects updated info inside Settings > About ("Giới thiệu").
fn build_info() {
    let manifest_dir = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    for rel in ["Cargo.toml", "build.rs", "macos/Info.plist", "macos/bundle.sh"] {
        println!("cargo:rerun-if-changed={}", manifest_dir.join(rel).display());
    }
    watch_tree(&manifest_dir.join("src"));
    for env_key in ["YTM_VERSION", "YTM_BUILD_NUMBER", "YTM_BUILD_TIME"] {
        println!("cargo:rerun-if-env-changed={env_key}");
    }

    let build_number = std::env::var("YTM_BUILD_NUMBER")
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .or_else(|| command_output("date", &["+%Y%m%d.%H%M"]))
        .unwrap_or_else(|| {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            secs.to_string()
        });
    let build_time = std::env::var("YTM_BUILD_TIME")
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .or_else(|| command_output("date", &["+%d/%m/%Y %H:%M"]))
        .unwrap_or_else(|| build_number.clone());

    let raw_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_else(|_| std::env::consts::OS.to_owned());
    let target_os = match raw_os.as_str() {
        "macos" => "macOS",
        "linux" => "Linux",
        "windows" => "Windows",
        other => other,
    };
    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_else(|_| std::env::consts::ARCH.to_owned());
    let build_platform = format!("{target_os} • {target_arch}");

    let out = format!(
        "pub const BUILD_NUMBER: &str = {build_number:?};\npub const BUILD_TIME: &str = {build_time:?};\npub const BUILD_PLATFORM: &str = {build_platform:?};\n"
    );
    std::fs::write(std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("build_info.rs"), out).unwrap();
}
