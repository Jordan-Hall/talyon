fn main() {
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        return;
    }
    println!("cargo:rerun-if-changed=native/gd_deterministic.c");
    println!("cargo:rerun-if-changed=native/gd_deterministic.h");
    let mut build = cc::Build::new();
    build.file("native/gd_deterministic.c");
    if build.get_compiler().is_like_msvc() {
        build.flag("/std:c11").flag("/fp:strict");
    } else {
        build
            .std("c11")
            .flag("-ffp-contract=off")
            .flag("-fno-fast-math");
        println!("cargo:rustc-link-lib=m");
    }
    build.compile("gd_deterministic");
}
