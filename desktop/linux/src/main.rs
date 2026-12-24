#[cfg(feature = "native-gtk")]
fn main() -> gtk4::glib::ExitCode {
    talyon_desktop::ui::app::run()
}

#[cfg(not(feature = "native-gtk"))]
fn main() {
    eprintln!("This was built without its windows. Build it with: cargo build --release --features native-gtk");
    std::process::exit(1);
}
