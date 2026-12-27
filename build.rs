//! Compila la biblioteca de C++ que cambia el tempo sin cambiar el tono.

fn main() {
    let folder = "vendor/signalsmith";
    println!("cargo::rerun-if-changed={folder}");
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .file(format!("{folder}/puente.cpp"))
        .include(folder)
        // Siempre optimizada: sin esto no llega a tiempo real en modo desarrollo.
        .opt_level(3)
        .flag_if_supported("-fno-math-errno")
        .warnings(false)
        .compile("kompas_stretch");
}
