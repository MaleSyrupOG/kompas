//! Compila la biblioteca de C++ que cambia el tempo sin cambiar el tono y, en Windows,
//! pone al ejecutable su icono y sus datos.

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

    let icon = "instalador/kompas.ico";
    println!("cargo::rerun-if-changed={icon}");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|system| system == "windows") {
        let result = winresource::WindowsResource::new()
            .set_icon(icon)
            .set("ProductName", "Kompas")
            .set("FileDescription", "Kompas")
            .set("CompanyName", "Aleix")
            .set_language(0x0C0A)
            .compile();
        // El programa funciona igual sin icono, así que no impide compilarlo.
        if let Err(error) = result {
            println!("cargo::warning=El ejecutable se queda sin icono: {error}");
        }
    }
}
