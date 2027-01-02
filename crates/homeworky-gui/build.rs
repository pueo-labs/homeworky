//! Compiles the declarative Slint UI (`ui/app.slint`) into pure native Rust code.

fn main() {
    // Tests find buttons by their spoken label, which needs element names. Releases leave them out.
    let debug = std::env::var("PROFILE").is_ok_and(|p| p != "release");
    let config = slint_build::CompilerConfiguration::new().with_debug_info(debug);
    slint_build::compile_with_config("ui/app.slint", config).expect("compile Slint UI");
}
