mod app;
mod commands;
#[cfg(feature = "dev")]
mod dev;
mod draw;
mod editor;
mod export;
mod long;
mod pictures;
mod quick;
mod seek;
mod settings;
mod side;
mod tabs;
mod theme;
mod window;

fn main() {
    app::run();
}
