#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod anim;
mod ipc_client;
mod layout;
mod paint;
mod platform;
mod text;
mod theme;

use crate::ipc_client::{ConnectOutcome, IpcClient};
use crate::layout::WindowMode;

fn parse_anchor(raw: &str) -> Option<(i32, i32, i32, i32)> {
    let mut parts = raw.split(',');
    let x = parts.next()?.trim().parse::<i32>().ok()?;
    let y = parts.next()?.trim().parse::<i32>().ok()?;
    let w = parts.next()?.trim().parse::<i32>().ok()?;
    let h = parts.next()?.trim().parse::<i32>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((x, y, w, h))
}

fn parse_args<I, S>(args: I) -> WindowMode
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut popup = false;
    let mut menu = false;
    let mut anchor: Option<(i32, i32, i32, i32)> = None;
    let mut iter = args.into_iter();

    while let Some(arg) = iter.next() {
        let s = arg.as_ref();
        if s == "--popup" {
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

    if menu {
        WindowMode::Menu { anchor }
    } else if popup {
        WindowMode::Popup { anchor }
    } else {
        WindowMode::Main
    }
}

fn main() {
    let mode = parse_args(std::env::args().skip(1));
    match IpcClient::connect_and_bootstrap(mode) {
        ConnectOutcome::FocusedExisting => {}
        ConnectOutcome::Ready {
            client,
            rx,
            initial_state,
            pending_messages,
        } => {
            platform::run(mode, client, rx, initial_state, pending_messages);
        }
        ConnectOutcome::Failed => {
            debuds_core::logging::log_error("ui", "failed to connect to debuds-daemon IPC");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_default_is_main() {
        assert_eq!(parse_args(Vec::<&str>::new()), WindowMode::Main);
    }

    #[test]
    fn parse_popup_without_anchor() {
        assert_eq!(parse_args(["--popup"]), WindowMode::Popup { anchor: None });
    }

    #[test]
    fn parse_popup_with_space_separated_anchor() {
        assert_eq!(
            parse_args(["--popup", "--anchor", "1800,1040,24,24"]),
            WindowMode::Popup {
                anchor: Some((1800, 1040, 24, 24))
            }
        );
    }

    #[test]
    fn parse_popup_with_equals_anchor_and_negative_coords() {
        assert_eq!(
            parse_args(["--popup", "--anchor=-1200,40,32,32"]),
            WindowMode::Popup {
                anchor: Some((-1200, 40, 32, 32))
            }
        );
    }

    #[test]
    fn parse_popup_with_malformed_anchor_falls_back_to_none() {
        assert_eq!(
            parse_args(["--popup", "--anchor", "10,20,30"]),
            WindowMode::Popup { anchor: None }
        );
        assert_eq!(
            parse_args(["--popup", "--anchor", "a,b,c,d"]),
            WindowMode::Popup { anchor: None }
        );
    }

    #[test]
    fn parse_menu_with_anchor() {
        assert_eq!(
            parse_args(["--menu", "--anchor", "1820,1030,1,1"]),
            WindowMode::Menu {
                anchor: Some((1820, 1030, 1, 1))
            }
        );
        assert_eq!(parse_args(["--menu"]), WindowMode::Menu { anchor: None });
    }
}
