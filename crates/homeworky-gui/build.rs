//! Compiles the declarative Slint UI (`ui/app.slint`) into pure native Rust code.

fn main() {
    slint_build::compile("ui/app.slint").expect("compile Slint UI");
}
