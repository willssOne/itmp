fn main() {
    // The Cinema renderer and GPUI's layout both keep large frames on the main thread's stack;
    // Windows' 1 MB default is too small for debug builds (and tight for release).
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.contains("windows") && target.contains("msvc") {
        println!("cargo:rustc-link-arg-bins=/STACK:16777216");
    }
    // The program's icon, also shown by its window and in the taskbar.
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=packaging/windows/icon.rc");
        println!("cargo:rerun-if-changed=packaging/windows/pear-music.ico");
        embed_resource::compile("packaging/windows/icon.rc", embed_resource::NONE).manifest_optional().unwrap();
    }
}
