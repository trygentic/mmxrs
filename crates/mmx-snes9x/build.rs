use std::{env, path::PathBuf, process::Command};
fn main() {
    let wasm = env::var("CARGO_CFG_TARGET_ARCH").unwrap() == "wasm32";
    let target = env::var("CARGO_CFG_TARGET_OS").unwrap();
    let library = match target.as_str() {
        _ if wasm => "snes9x_libretro_emscripten.bc",
        "macos" => "snes9x_libretro.dylib",
        "linux" => "snes9x_libretro.so",
        "windows" => "snes9x_libretro.dll",
        other => panic!("no Snes9x build for target OS {other:?}"),
    };
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    for p in ["tools/snes9x-trial", "vendor/snes9x"] {
        println!("cargo:rerun-if-changed={}", root.join(p).display());
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("snes9x");
    // sh is MSYS/Git Bash on Windows: hand it forward slashes.
    let posix = |p: &PathBuf| p.display().to_string().replace('\\', "/");
    let mut build = Command::new("sh");
    build
        .arg(posix(&root.join("tools/snes9x-trial/build.sh")))
        .env("SNES9X_TRIAL_OUT", posix(&out));
    if wasm {
        build.env("SNES9X_PLATFORM", "emscripten");
    }
    let status = build
        .status()
        .expect("launch Snes9x build (needs sh, make and a C++17 compiler; emscripten for wasm)");
    assert!(
        status.success(),
        "Snes9x build failed; see build log in {}",
        out.display()
    );
    let fingerprint = std::fs::read_to_string(out.join("patch-sha256.txt")).unwrap();
    println!(
        "cargo:rustc-env=MMX_SNES9X_BUILD_ID=snes9x-1bcc369-host1-{}",
        fingerprint.trim()
    );
    if wasm {
        link_wasm(&out, library);
    } else {
        println!(
            "cargo:rustc-env=MMX_SNES9X_LIBRARY={}",
            out.join(library).display()
        );
    }
}

/// Link the core and emscripten's C/C++ runtime into the Rust wasm module.
/// malloc is not linked: the Rust side provides it (see `wasm_libc.rs`), so
/// only Rust's allocator grows linear memory.
fn link_wasm(out: &PathBuf, library: &str) {
    std::fs::copy(out.join(library), out.join("libsnes9x_mmx.a")).unwrap();
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=snes9x_mmx");
    let cache = Command::new("em-config")
        .arg("CACHE")
        .output()
        .expect("run em-config (emscripten must be on PATH)");
    let cache = String::from_utf8(cache.stdout).unwrap();
    let sysroot = PathBuf::from(cache.trim()).join("sysroot/lib/wasm32-emscripten");
    println!("cargo:rustc-link-search=native={}", sysroot.display());
    for lib in ["c++-noexcept", "c++abi-noexcept", "c", "clang_rt.builtins"] {
        println!("cargo:rustc-link-lib=static={lib}");
    }
}
