mod app;
mod icons;
#[cfg(target_os = "macos")]
mod icons_mac;
#[cfg(windows)]
mod icons_win;
mod launcher;
#[cfg(feature = "papirus-icons")]
mod papirus;
mod theme;
mod ui;

use app::Sought;

fn main() -> iced::Result {
    iced::daemon(Sought::new, Sought::update, Sought::view)
        .title(Sought::title)
        .theme(Sought::theme)
        .subscription(Sought::subscription)
        .run()
}
