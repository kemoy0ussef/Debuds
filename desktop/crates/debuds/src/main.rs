#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use debuds_ui::{WindowMode, parse_anchor};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LaunchMode {
    Daemon,
    Quit,
    Ui(WindowMode),
}

fn parse_launch_mode<I, S>(args: I) -> LaunchMode
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut quit = false;
    let mut background = false;
    let mut popup = false;
    let mut menu = false;
    let mut anchor: Option<(i32, i32, i32, i32)> = None;
    let mut iter = args.into_iter();

    while let Some(arg) = iter.next() {
        let s = arg.as_ref();
        if s == "--quit" {
            quit = true;
        } else if s == "--background" {
            background = true;
        } else if s == "--popup" {
            popup = true;
        } else if s == "--menu" {
            menu = true;
        } else if s == "--anchor" {
            if let Some(val) = iter.next() {
                anchor = parse_anchor(val.as_ref());
            }
        } else if let Some(rest) = s.strip_prefix("--anchor=") {
            anchor = parse_anchor(rest);
        }
    }

    if quit {
        LaunchMode::Quit
    } else if background {
        LaunchMode::Daemon
    } else if menu {
        LaunchMode::Ui(WindowMode::Menu { anchor })
    } else if popup {
        LaunchMode::Ui(WindowMode::Popup { anchor })
    } else {
        LaunchMode::Ui(WindowMode::Main)
    }
}

fn main() {
    match parse_launch_mode(std::env::args().skip(1)) {
        LaunchMode::Daemon => debuds_daemon::run_daemon(true),
        LaunchMode::Quit => {
            let _ = debuds_ui::quit_running_daemon();
        }
        LaunchMode::Ui(mode) => debuds_ui::run_ui(mode),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_default_is_ui_main() {
        assert_eq!(
            parse_launch_mode(Vec::<&str>::new()),
            LaunchMode::Ui(WindowMode::Main)
        );
    }

    #[test]
    fn parse_background_is_daemon() {
        assert_eq!(parse_launch_mode(["--background"]), LaunchMode::Daemon);
    }

    #[test]
    fn parse_quit_takes_precedence() {
        assert_eq!(parse_launch_mode(["--quit"]), LaunchMode::Quit);
        assert_eq!(
            parse_launch_mode(["--background", "--quit"]),
            LaunchMode::Quit
        );
        assert_eq!(
            parse_launch_mode(["--popup", "--quit", "--anchor", "10,20,30,40"]),
            LaunchMode::Quit
        );
    }

    #[test]
    fn parse_popup_and_anchor_variants() {
        assert_eq!(
            parse_launch_mode(["--popup"]),
            LaunchMode::Ui(WindowMode::Popup { anchor: None })
        );
        assert_eq!(
            parse_launch_mode(["--popup", "--anchor", "1800,1040,24,24"]),
            LaunchMode::Ui(WindowMode::Popup {
                anchor: Some((1800, 1040, 24, 24))
            })
        );
        assert_eq!(
            parse_launch_mode(["--popup", "--anchor=-1200,40,32,32"]),
            LaunchMode::Ui(WindowMode::Popup {
                anchor: Some((-1200, 40, 32, 32))
            })
        );
    }

    #[test]
    fn parse_menu_and_anchor_variants() {
        assert_eq!(
            parse_launch_mode(["--menu"]),
            LaunchMode::Ui(WindowMode::Menu { anchor: None })
        );
        assert_eq!(
            parse_launch_mode(["--menu", "--anchor", "1820,1030,1,1"]),
            LaunchMode::Ui(WindowMode::Menu {
                anchor: Some((1820, 1030, 1, 1))
            })
        );
    }

    #[test]
    fn parse_malformed_anchors_fall_back_to_none() {
        assert_eq!(
            parse_launch_mode(["--popup", "--anchor", "10,20,30"]),
            LaunchMode::Ui(WindowMode::Popup { anchor: None })
        );
        assert_eq!(
            parse_launch_mode(["--popup", "--anchor=a,b,c,d"]),
            LaunchMode::Ui(WindowMode::Popup { anchor: None })
        );
        assert_eq!(
            parse_launch_mode(["--menu", "--anchor", "1,2,3,4,5"]),
            LaunchMode::Ui(WindowMode::Menu { anchor: None })
        );
    }
}
