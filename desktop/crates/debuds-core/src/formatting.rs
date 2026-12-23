use crate::model::{CaseBattery, DeviceSnapshot, EarbudBattery};

const SECONDS_PER_MINUTE: u64 = 60;
const SECONDS_PER_HOUR: u64 = 3600;
const SECONDS_PER_DAY: u64 = 86_400;
const SECONDS_PER_MONTH: u64 = 2_592_000;
const SECONDS_PER_YEAR: u64 = 31_536_000;

struct TimeUnitBucket {
    limit: u64,
    divisor: u64,
    singular: &'static str,
    plural: &'static str,
}

const TIME_UNITS: [TimeUnitBucket; 4] = [
    TimeUnitBucket {
        limit: SECONDS_PER_HOUR,
        divisor: SECONDS_PER_MINUTE,
        singular: "minute",
        plural: "minutes",
    },
    TimeUnitBucket {
        limit: SECONDS_PER_DAY,
        divisor: SECONDS_PER_HOUR,
        singular: "hour",
        plural: "hours",
    },
    TimeUnitBucket {
        limit: SECONDS_PER_MONTH,
        divisor: SECONDS_PER_DAY,
        singular: "day",
        plural: "days",
    },
    TimeUnitBucket {
        limit: SECONDS_PER_YEAR,
        divisor: SECONDS_PER_MONTH,
        singular: "month",
        plural: "months",
    },
];

fn format_earbud_slot(label: &str, bud: Option<EarbudBattery>) -> String {
    match bud {
        Some(b) if b.is_charging => format!("{label} {}% \u{26A1}", b.percentage),
        Some(b) => format!("{label} {}%", b.percentage),
        None => format!("{label} \u{2014}"),
    }
}

pub fn format_tray_tooltip(snapshot: &DeviceSnapshot) -> String {
    let left = format_earbud_slot("Left", snapshot.left);
    let right = format_earbud_slot("Right", snapshot.right);
    let case_line = match snapshot.case_battery.percentage {
        Some(pct) if snapshot.case_battery.is_live && snapshot.case_battery.is_charging => {
            format!("Case {pct}% \u{26A1}")
        }
        Some(pct) if snapshot.case_battery.is_live => format!("Case {pct}%"),
        Some(pct) => format!("Case {pct}% (Last known)"),
        None => "Case \u{2014}".to_string(),
    };

    format!("Redmi Buds 6 Play\n{left} \u{00B7} {right}\n{case_line}")
}

pub fn format_relative_time(unix_seconds: u64, now_seconds: u64) -> String {
    let diff_seconds = now_seconds.saturating_sub(unix_seconds);
    if diff_seconds < SECONDS_PER_MINUTE {
        return "just now".to_string();
    }

    for unit in TIME_UNITS {
        if diff_seconds < unit.limit {
            let value = diff_seconds / unit.divisor;
            let label = if value == 1 {
                unit.singular
            } else {
                unit.plural
            };
            return format!("{value} {label} ago");
        }
    }

    let years = diff_seconds / SECONDS_PER_YEAR;
    let label = if years == 1 { "year" } else { "years" };
    format!("{years} {label} ago")
}

pub fn format_case_caption(case_battery: &CaseBattery, now_seconds: u64) -> Option<String> {
    if case_battery.is_live || case_battery.percentage.is_none() {
        return None;
    }

    match case_battery.last_updated_at {
        Some(updated_at) => Some(format!(
            "Last known \u{00B7} {}",
            format_relative_time(updated_at, now_seconds)
        )),
        None => Some("Last known".to_string()),
    }
}

pub fn compute_popup_position(
    tray: (i32, i32, i32, i32),
    popup: (i32, i32),
    work: (i32, i32, i32, i32),
    margin: i32,
) -> (i32, i32) {
    let (tray_x, tray_y, tray_w, tray_h) = tray;
    let (popup_w, popup_h) = popup;
    let (work_x, work_y, work_w, work_h) = work;

    let work_right = work_x + work_w;
    let work_bottom = work_y + work_h;
    let tray_center_x = tray_x + tray_w / 2;
    let tray_center_y = tray_y + tray_h / 2;

    let min_x = work_x + margin;
    let max_x = (work_right - popup_w - margin).max(min_x);
    let min_y = work_y + margin;
    let max_y = (work_bottom - popup_h - margin).max(min_y);

    let (raw_x, raw_y) = if tray_y >= work_bottom {
        // Bottom taskbar (standard Windows)
        (tray_center_x - popup_w / 2, work_bottom - popup_h - margin)
    } else if tray_y + tray_h <= work_y {
        // Top taskbar
        (tray_center_x - popup_w / 2, work_y + margin)
    } else if tray_x >= work_right {
        // Right taskbar
        (work_right - popup_w - margin, tray_center_y - popup_h / 2)
    } else if tray_x + tray_w <= work_x {
        // Left taskbar
        (work_x + margin, tray_center_y - popup_h / 2)
    } else {
        // Tray overflow flyout or floating area: anchor above tray icon if room, else below
        let above_y = tray_y - popup_h - margin;
        let y = if above_y >= min_y {
            above_y
        } else {
            tray_y + tray_h + margin
        };
        (tray_center_x - popup_w / 2, y)
    };

    (raw_x.clamp(min_x, max_x), raw_y.clamp(min_y, max_y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ConnectionStatus, LowLatencyState};

    #[test]
    fn tooltip_formats_all_battery_and_charging_states_within_windows_limit() {
        let live = DeviceSnapshot {
            status: ConnectionStatus::Connected,
            reason: None,
            left: Some(EarbudBattery {
                percentage: 90,
                is_charging: false,
            }),
            right: Some(EarbudBattery {
                percentage: 85,
                is_charging: true,
            }),
            case_battery: CaseBattery {
                percentage: Some(70),
                is_charging: true,
                is_live: true,
                last_updated_at: Some(1_700_000_000),
            },
            low_latency: LowLatencyState {
                enabled: Some(true),
                pending: false,
            },
        };
        let tip = format_tray_tooltip(&live);
        assert_eq!(
            tip,
            "Redmi Buds 6 Play\nLeft 90% \u{00B7} Right 85% \u{26A1}\nCase 70% \u{26A1}"
        );
        assert!(tip.encode_utf16().count() < 128);

        let last_known = DeviceSnapshot {
            left: None,
            right: Some(EarbudBattery {
                percentage: 100,
                is_charging: false,
            }),
            case_battery: CaseBattery {
                percentage: Some(65),
                is_charging: false,
                is_live: false,
                last_updated_at: Some(1_700_000_000),
            },
            ..live
        };
        let tip2 = format_tray_tooltip(&last_known);
        assert_eq!(
            tip2,
            "Redmi Buds 6 Play\nLeft \u{2014} \u{00B7} Right 100%\nCase 65% (Last known)"
        );
        assert!(tip2.encode_utf16().count() < 128);
    }

    #[test]
    fn relative_time_covers_all_buckets_and_singular_plural() {
        let now = 2_000_000_000;
        assert_eq!(format_relative_time(now + 100, now), "just now");
        assert_eq!(format_relative_time(now - 59, now), "just now");
        assert_eq!(format_relative_time(now - 60, now), "1 minute ago");
        assert_eq!(format_relative_time(now - 120, now), "2 minutes ago");
        assert_eq!(format_relative_time(now - 3600, now), "1 hour ago");
        assert_eq!(format_relative_time(now - 7200, now), "2 hours ago");
        assert_eq!(format_relative_time(now - 86_400, now), "1 day ago");
        assert_eq!(format_relative_time(now - 172_800, now), "2 days ago");
        assert_eq!(format_relative_time(now - 2_592_000, now), "1 month ago");
        assert_eq!(format_relative_time(now - 5_184_000, now), "2 months ago");
        assert_eq!(format_relative_time(now - 31_536_000, now), "1 year ago");
        assert_eq!(format_relative_time(now - 63_072_000, now), "2 years ago");
    }

    #[test]
    fn case_caption_only_appears_for_stale_non_live_percentages() {
        let now = 1_700_000_300;
        assert_eq!(
            format_case_caption(
                &CaseBattery {
                    percentage: Some(80),
                    is_charging: false,
                    is_live: true,
                    last_updated_at: Some(1_700_000_000),
                },
                now,
            ),
            None
        );
        assert_eq!(
            format_case_caption(
                &CaseBattery {
                    percentage: None,
                    is_charging: false,
                    is_live: false,
                    last_updated_at: None,
                },
                now,
            ),
            None
        );
        assert_eq!(
            format_case_caption(
                &CaseBattery {
                    percentage: Some(75),
                    is_charging: false,
                    is_live: false,
                    last_updated_at: None,
                },
                now,
            ),
            Some("Last known".to_string())
        );
        assert_eq!(
            format_case_caption(
                &CaseBattery {
                    percentage: Some(75),
                    is_charging: false,
                    is_live: false,
                    last_updated_at: Some(1_700_000_000),
                },
                now,
            ),
            Some("Last known \u{00B7} 5 minutes ago".to_string())
        );
    }

    #[test]
    fn popup_position_handles_all_four_edges_and_overflow_fallback() {
        // Bottom taskbar
        let (x, y) =
            compute_popup_position((1780, 1044, 32, 36), (320, 260), (0, 0, 1920, 1040), 10);
        assert_eq!((x, y), (1920 - 320 - 10, 1040 - 260 - 10));

        // Top taskbar
        let (tx, ty) =
            compute_popup_position((900, 0, 32, 36), (320, 260), (0, 40, 1920, 1040), 10);
        assert_eq!((tx, ty), (916 - 160, 50));

        // Right taskbar
        let (rx, ry) =
            compute_popup_position((1864, 960, 56, 32), (320, 260), (0, 0, 1860, 1080), 10);
        assert_eq!((rx, ry), (1860 - 320 - 10, 1080 - 260 - 10));

        // Left taskbar
        let (lx, ly) =
            compute_popup_position((0, 500, 56, 32), (320, 260), (60, 0, 1860, 1080), 10);
        assert_eq!((lx, ly), (70, 516 - 130));

        // Floating / overflow near bottom -> anchors above
        let (ox, oy) =
            compute_popup_position((1600, 900, 32, 32), (320, 260), (0, 0, 1920, 1040), 10);
        assert_eq!((ox, oy), (1616 - 160, 900 - 260 - 10));

        // Floating / overflow near top -> anchors below
        let (fx, fy) =
            compute_popup_position((400, 20, 32, 32), (320, 260), (0, 0, 1920, 1040), 10);
        assert_eq!((fx, fy), (416 - 160, 20 + 32 + 10));
    }
}
