mod app;
#[cfg(feature = "dev")]
mod dev;
mod commands;
mod editor;
mod export;
mod pictures;
mod quick;
mod side;
mod settings;
mod theme;
mod window;

fn main() {
    app::run();
}
