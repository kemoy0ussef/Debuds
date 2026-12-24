fn main() {
    println!("cargo:rerun-if-changed=../../assets/debuds.ico");
    println!("cargo:rerun-if-changed=../../assets/debuds.exe.manifest");

    #[cfg(target_os = "windows")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon_with_id("../../assets/debuds.ico", "1");
        res.set_manifest_file("../../assets/debuds.exe.manifest");
        res.set("ProductName", "Debuds");
        res.set("FileDescription", "Debuds — Redmi Buds 6 Play Companion");
        res.compile().expect("failed to compile Windows resources");
    }
}
