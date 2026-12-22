fn main() {
    // The Cinema renderer and GPUI's layout both keep large frames on the main thread's stack;
    // Windows' 1 MB default is too small for debug builds (and tight for release).
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.contains("windows") && target.contains("msvc") {
        println!("cargo:rustc-link-arg-bins=/STACK:16777216");
    }
    #[cfg(not(windows))]
    if target.ends_with("windows-msvc") {
        // GPUI embeds the common-controls manifest only on native Windows hosts.
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        for (dir, file) in [("packaging/windows", "icon"), ("vendor/gpui/resources/windows", "gpui")] {
            println!("cargo:rerun-if-changed={dir}");
            let res = out.join(format!("{file}.res"));
            let cwd = if file == "gpui" { "vendor/gpui" } else { "." };
            let rc = if file == "gpui" { "resources/windows/gpui.rc" } else { "packaging/windows/icon.rc" };
            let status = std::process::Command::new("llvm-rc").current_dir(cwd)
                .arg("/FO").arg(&res).arg(rc).status().expect("run llvm-rc");
            assert!(status.success(), "failed to compile {rc}");
            println!("cargo:rustc-link-arg={}", res.display());
        }
    }
    // The program's icon, also shown by its window and in the taskbar.
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=packaging/windows/icon.rc");
        println!("cargo:rerun-if-changed=packaging/windows/pear-music.ico");
        embed_resource::compile("packaging/windows/icon.rc", embed_resource::NONE).manifest_optional().unwrap();
    }
}
