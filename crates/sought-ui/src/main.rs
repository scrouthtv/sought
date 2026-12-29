#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use sought_ui::app::Sought;

fn main() -> iced::Result {
    iced::daemon(Sought::new, Sought::update, Sought::view)
        .title(Sought::title)
        .theme(Sought::theme)
        .subscription(Sought::subscription)
        .run()
}
