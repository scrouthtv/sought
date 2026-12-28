mod app;
mod icons;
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
