use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=csrc/ldac_shim.c");
    println!("cargo:rerun-if-env-changed=LIBLDAC_SRC_DIR");

    let mut build = cc::Build::new();
    build.file("csrc/ldac_shim.c");
    build.std("c11");
    build.warnings(true);

    if let Ok(src_dir) = env::var("LIBLDAC_SRC_DIR") {
        let dir = PathBuf::from(src_dir);
        let inc = dir.join("inc");
        let src = dir.join("src");
        if inc.is_dir() && src.is_dir() {
            println!("cargo:rustc-cfg=upstream_libldac");
            build.define("MAX5S_USE_UPSTREAM_LIBLDAC", None);
            build.include(&inc);
            build.include(&src);
            for file in ["ldacBT.c", "ldaclib.c", "ldacBT_abr.c"] {
                let p = src.join(file);
                if p.is_file() {
                    build.file(p);
                }
            }
        }
    }

    build.compile("max5s_ldac_shim");
}
