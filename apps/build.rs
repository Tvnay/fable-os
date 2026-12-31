fn main() {
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    for app in ["calc", "connekt", "monitor", "play", "share", "text", "tour", "view"] {
        slint_build::compile_with_output_path(format!("ui/{app}.slint"), out.join(format!("{app}.rs")), slint_build::CompilerConfiguration::new()).unwrap();
        println!("cargo:rerun-if-changed=ui/{app}.slint");
    }
    println!("cargo:rerun-if-changed=ui/kit.slint");
}
