fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Raw disk access needs administrator rights. Only for the program itself:
    // test binaries must keep running without elevation.
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:level='requireAdministrator' uiAccess='false'");
}
