mod app;
#[cfg(feature = "dev")]
mod dev;
mod editor;
mod theme;
mod window;

fn main() {
    app::run();
}
