fn main() {
    println!("cargo:rustc-check-cfg=cfg(has_local_stress_matrix)");
    println!("cargo:rerun-if-changed=../../tools/stress/stress_matrix.rs");
    if std::path::Path::new("../../tools/stress/stress_matrix.rs").is_file() {
        println!("cargo:rustc-cfg=has_local_stress_matrix");
    }
}