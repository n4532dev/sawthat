use std::{env, fs, path::PathBuf};

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ffmpeg = root.join("vendor/ffmpeg");

    cc::Build::new()
        .file("src/engine/av.c")
        .include(ffmpeg.join("include"))
        .flag_if_supported("/std:c11")
        .warnings(false)
        .compile("sawthatav");
    println!("cargo:rerun-if-changed=src/engine/av.c");
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rustc-link-search=native={}", ffmpeg.join("lib").display());
    for lib in ["avcodec", "avformat", "avutil"] {
        println!("cargo:rustc-link-lib=dylib={lib}");
    }

    println!("cargo:rerun-if-changed=.env");
    for line in fs::read_to_string(root.join(".env")).unwrap_or_default().lines() {
        if let Some((name, value)) = line.split_once('=').filter(|(name, value)| name.starts_with("SAWTHAT_") && !value.trim().is_empty()) {
            println!("cargo:rustc-env={}={}", name.trim(), value.trim());
        }
    }

    let target = PathBuf::from(env::var("OUT_DIR").unwrap()).ancestors().nth(3).unwrap().to_path_buf();
    for entry in fs::read_dir(ffmpeg.join("bin")).expect("vendor/ffmpeg/bin is missing, see readme").flatten() {
        let to = target.join(entry.file_name());
        if !to.exists() {
            fs::copy(entry.path(), to).unwrap();
        }
    }

    tauri_build::build();
}
