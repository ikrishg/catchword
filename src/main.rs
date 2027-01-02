mod app;
mod commands;
#[cfg(feature = "dev")]
mod dev;
mod draw;
mod editor;
mod export;
mod findbar;
mod finder;
mod fromweb;
mod long;
mod picfiles;
mod paging;
mod pictures;
mod present;
mod quick;
mod relink;
mod search;
mod seek;
mod settings;
mod share;
mod side;
mod theme;
mod window;
mod zoom;

fn main() {
    if finder::inside() {
        finder::run();
    }
    app::run();
}
