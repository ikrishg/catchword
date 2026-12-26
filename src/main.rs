mod app;
#[cfg(feature = "dev")]
mod dev;
mod editor;
mod pictures;
mod settings;
mod theme;
mod window;

fn main() {
    app::run();
}
