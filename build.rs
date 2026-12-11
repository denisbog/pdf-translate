fn main() {
    #[cfg(windows)]
    winres::WindowsResource::new()
        .set_icon("assets/icon.ico")
        .compile()
        .expect("failed to embed assets/icon.ico into the executable");
}
