fn main() {
    println!("cargo:rerun-if-changed=assets/app-icon.ico");
    println!("cargo:rerun-if-changed=build.rs");

    #[cfg(windows)]
    {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            let mut res = winresource::WindowsResource::new();
            res.set_icon("assets/app-icon.ico");
            res.set("ProductName", "MiBuds Control");
            res.set(
                "FileDescription",
                "Control estilo Xiaomi Earbuds para Redmi Buds 6 Pro",
            );
            res.set("OriginalFilename", "mibuds-control.exe");
            res.compile()
                .expect("Error al compilar recursos e icono de Windows");
        }
    }
}
