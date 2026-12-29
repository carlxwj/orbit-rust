//! Met l'icône et la version dans l'exe.
fn main() {
    println!("cargo::rerun-if-changed=assets/orbit.ico");
    winresource::WindowsResource::new().set_icon("assets/orbit.ico").set("ProductName", "Orbit").set("FileDescription", "Orbit").compile().expect("icône");
}
