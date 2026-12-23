use std::path::Path;

fn main() {
    let native = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../native");
    cxx_build::bridge("src/stretch.rs")
        .file(native.join("timestretch/timestretch.cpp"))
        .include(native.join("timestretch"))
        .std("c++17")
        .opt_level(3)
        .compile("dub_native_timestretch");

    // Só existe o que sondar quando o whisper.cpp é compilado com Vulkan.
    if std::env::var_os("CARGO_FEATURE_WHISPER_VULKAN").is_some() {
        cc::Build::new()
            .cpp(true)
            .file(native.join("vulkan_probe/vulkan_probe.cpp"))
            .std("c++17")
            .compile("dub_native_vulkan_probe");
        println!("cargo:rerun-if-changed=../../native/vulkan_probe/vulkan_probe.cpp");
    }

    println!("cargo:rerun-if-changed=src/stretch.rs");
    println!("cargo:rerun-if-changed=../../native/timestretch/timestretch.cpp");
    println!("cargo:rerun-if-changed=../../native/timestretch/timestretch.h");
}
