fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico")
            .set_manifest(include_str!("assets/app.manifest"))
            .set_language(0x0804)
            .set("ProductName", "凡日历")
            .set("FileDescription", "凡日历 · 轻量 Windows 桌面日历")
            .set("InternalName", "zhishi-calendar")
            .set("OriginalFilename", "zhishi-calendar.exe")
            .set("CompanyName", "mithmiig")
            .set("LegalCopyright", "Copyright (c) 2026 Mad-hu. MIT License.");
        res.compile().expect("编译 Windows 资源失败");
    }
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    println!("cargo:rerun-if-changed=build.rs");
}
