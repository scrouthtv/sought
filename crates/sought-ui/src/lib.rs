pub mod app;
pub mod icons;
#[cfg(target_os = "macos")]
mod icons_mac;
#[cfg(windows)]
mod icons_win;
pub mod launcher;
#[cfg(feature = "papirus-icons")]
mod papirus;
pub mod theme;
pub mod ui;
