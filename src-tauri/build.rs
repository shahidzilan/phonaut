fn main() {
    // The speech engine's graphics code asks which macOS it runs on. The answer is in
    // clang's own library, which Rust doesn't link by itself.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
        && let Ok(clang) = std::process::Command::new("clang").arg("--print-resource-dir").output()
    {
        println!("cargo:rustc-link-search={}/lib/darwin", String::from_utf8_lossy(&clang.stdout).trim());
        println!("cargo:rustc-link-lib=static=clang_rt.osx");
    }
    tauri_build::build()
}
