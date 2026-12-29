fn main() {
    println!("cargo:rerun-if-changed=ui");
    slint_build::compile("ui/ruststrap.slint").expect("failed to compile Slint UI");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    {
        let mut res = winres::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        if let Err(err) = res.compile() {
            panic!("failed to embed assets/icon.ico: {err}");
        }
    }
}
