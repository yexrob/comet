//! Links the library of `net/ios.sh` if it was built, and only on iPhones:
//! the app can be built without Go.

fn main() {
    println!("cargo:rustc-check-cfg=cfg(embedded)");
    let out = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../net/out");
    let library = out.join("libcometnet.a");
    println!("cargo:rerun-if-changed={}", library.display());
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("ios") || !library.exists() {
        return;
    }
    println!("cargo:rustc-cfg=embedded");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=cometnet");
    println!("cargo:rustc-link-lib=resolv");
    for framework in ["CoreFoundation", "Security"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
