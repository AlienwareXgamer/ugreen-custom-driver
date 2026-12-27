fn main() {
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rustc-cdylib-link-arg=/MANIFEST:NO");
        if let Ok(manifest_dir) = std::env::var("CARGO_MANIFEST_DIR") {
            let def_path = std::path::Path::new(&manifest_dir).join("max5s_eq_apo.def");
            println!("cargo:rerun-if-changed={}", def_path.display());
            println!("cargo:rustc-cdylib-link-arg=/DEF:{}", def_path.display());
        }
    }
}
