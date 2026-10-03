fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_ARCH");
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        // The debug Web host's nested async constructors exceed wasm-ld's
        // default 1 MiB stack before the first frame. Keep this reservation
        // local to the Web cdylib; desktop executables use their platform stack.
        println!("cargo:rustc-link-arg-cdylib=-zstack-size=8388608");
    }
}
