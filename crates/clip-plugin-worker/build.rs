fn main() {
    println!("cargo:rerun-if-changed=ara");
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .include("ara/include")
        .file("ara/ara.cpp")
        .compile("clip_ara");
    println!("cargo:rustc-link-lib=dl");
}
