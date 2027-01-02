#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use sought_ui::app::Sought;

fn main() -> iced::Result {
    let mut args = std::env::args();
    let _exe = args.next();
    if args.next().as_deref() == Some("--elevated-helper") {
        let code = sought_elevate::server::run_helper_from_args(args);
        std::process::exit(if code == std::process::ExitCode::SUCCESS {
            0
        } else {
            1
        });
    }

    iced::daemon(Sought::new, Sought::update, Sought::view)
        .title(Sought::title)
        .theme(Sought::theme)
        .subscription(Sought::subscription)
        .run()
}
