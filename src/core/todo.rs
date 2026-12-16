use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TodoItem {
    pub id: u64,
    pub title: String,
    pub completed: bool,
    pub due_epoch_secs: Option<i64>,
    pub due_label: String,
    #[serde(default)]
    pub alerted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DueUrgency {
    None,
    Upcoming,
    DueSoon,
    Overdue,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(default)]
pub struct TodoList {
    pub items: Vec<TodoItem>,
    pub next_id: u64,
}

impl TodoList {
    pub fn add(
        &mut self,
        title: String,
        due_epoch_secs: Option<i64>,
        due_label: String,
    ) -> Option<u64> {
        let trimmed = title.trim();
        if trimmed.is_empty() {
            return None;
        }
        self.next_id = self.next_id.max(1);
        let id = self.next_id;
        self.next_id += 1;
        self.items.push(TodoItem {
            id,
            title: trimmed.to_string(),
            completed: false,
            due_epoch_secs,
            due_label,
            alerted: false,
        });
        self.sort_items();
        Some(id)
    }

    pub fn toggle_at(&mut self, idx: usize) -> bool {
        let Some(item) = self.items.get_mut(idx) else {
            return false;
        };
        item.completed = !item.completed;
        if item.completed {
            item.alerted = true;
        }
        self.sort_items();
        true
    }

    pub fn complete_by_id(&mut self, id: u64) -> bool {
        let Some(item) = self.items.iter_mut().find(|it| it.id == id) else {
            return false;
        };
        item.completed = true;
        item.alerted = true;
        self.sort_items();
        true
    }

    pub fn snooze_by_id(&mut self, id: u64, delta_secs: i64, now_epoch_secs: i64) -> bool {
        let Some(item) = self.items.iter_mut().find(|it| it.id == id) else {
            return false;
        };
        let target = now_epoch_secs.saturating_add(delta_secs.max(60));
        item.due_epoch_secs = Some(target);
        item.due_label = format_epoch_due_label(target, now_epoch_secs);
        item.alerted = false;
        item.completed = false;
        self.sort_items();
        true
    }

    pub fn remove_at(&mut self, idx: usize) -> bool {
        if idx < self.items.len() {
            self.items.remove(idx);
            true
        } else {
            false
        }
    }

    pub fn open_count(&self) -> usize {
        self.items.iter().filter(|it| !it.completed).count()
    }

    pub fn has_pending_due_checks(&self) -> bool {
        self.items
            .iter()
            .any(|it| !it.completed && !it.alerted && it.due_epoch_secs.is_some())
    }

    pub fn check_due(&mut self, now_epoch_secs: i64) -> Vec<TodoItem> {
        let mut fired = Vec::new();
        for item in &mut self.items {
            if item.completed || item.alerted {
                continue;
            }
            if let Some(due) = item.due_epoch_secs {
                if due <= now_epoch_secs {
                    item.alerted = true;
                    fired.push(item.clone());
                }
            }
        }
        fired
    }

    pub fn from_json(raw: &str) -> Option<Self> {
        let mut list: Self = serde_json::from_str(raw).ok()?;
        let max_id = list.items.iter().map(|i| i.id).max().unwrap_or(0);
        if list.next_id <= max_id {
            list.next_id = max_id + 1;
        }
        list.sort_items();
        Some(list)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    fn sort_items(&mut self) {
        self.items.sort_by_key(|it| {
            (
                it.completed,
                it.due_epoch_secs.is_none(),
                it.due_epoch_secs.unwrap_or(i64::MAX),
                it.id,
            )
        });
    }
}

pub fn item_due_badge(item: &TodoItem, now_epoch_secs: i64) -> (String, DueUrgency) {
    let Some(due) = item.due_epoch_secs else {
        return (String::new(), DueUrgency::None);
    };
    if item.completed {
        let lbl = if item.due_label.is_empty() {
            format_epoch_due_label(due, now_epoch_secs)
        } else {
            item.due_label.clone()
        };
        return (lbl, DueUrgency::None);
    }
    let rem = due - now_epoch_secs;
    if rem <= 0 {
        ("Overdue".to_string(), DueUrgency::Overdue)
    } else if rem <= 3600 {
        let mins = ((rem + 59) / 60).max(1);
        (format!("in {mins}m"), DueUrgency::DueSoon)
    } else {
        let lbl = format_epoch_due_label(due, now_epoch_secs);
        (lbl, DueUrgency::Upcoming)
    }
}

pub fn format_epoch_due_label(due_epoch_secs: i64, now_epoch_secs: i64) -> String {
    let (dy, dm, dd, dh, dmin, _) = unix_secs_to_ymd_hms(due_epoch_secs);
    let (ny, nm, nd, _, _, _) = unix_secs_to_ymd_hms(now_epoch_secs);
    if dy == ny && dm == nm && dd == nd {
        format!("{dh:02}:{dmin:02}")
    } else {
        let mon = match dm {
            1 => "Jan",
            2 => "Feb",
            3 => "Mar",
            4 => "Apr",
            5 => "May",
            6 => "Jun",
            7 => "Jul",
            8 => "Aug",
            9 => "Sep",
            10 => "Oct",
            11 => "Nov",
            _ => "Dec",
        };
        format!("{mon} {dd} {dh:02}:{dmin:02}")
    }
}

/// Parse `"HH:MM"`, `"YYYY-MM-DD HH:MM"`, `"+30m"`, or `"+1h"` in local clock coordinates.
pub fn parse_due_input(
    input: &str,
    now_ymd_hms: (i32, u8, u8, u8, u8, u8),
    now_epoch_secs: i64,
) -> Option<(i64, String)> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(rest) = trimmed.strip_prefix('+') {
        let lower = rest.trim().to_ascii_lowercase();
        if let Some(mins_str) = lower.strip_suffix('m') {
            if let Ok(mins) = mins_str.trim().parse::<i64>() {
                if mins > 0 && mins <= 10_080 {
                    let target = now_epoch_secs + mins * 60;
                    return Some((target, format_epoch_due_label(target, now_epoch_secs)));
                }
            }
        } else if let Some(hrs_str) = lower.strip_suffix('h') {
            if let Ok(hrs) = hrs_str.trim().parse::<i64>() {
                if hrs > 0 && hrs <= 720 {
                    let target = now_epoch_secs + hrs * 3600;
                    return Some((target, format_epoch_due_label(target, now_epoch_secs)));
                }
            }
        }
        return None;
    }

    if let Some((hh_str, mm_str)) = trimmed.split_once(':') {
        if !trimmed.contains('-') && !trimmed.contains(' ') && !trimmed.contains('T') {
            let hh = hh_str.trim().parse::<u8>().ok()?;
            let mm = mm_str.trim().parse::<u8>().ok()?;
            if hh < 24 && mm < 60 {
                let target = ymd_hms_to_unix_secs(now_ymd_hms.0, now_ymd_hms.1, now_ymd_hms.2, hh, mm, 0);
                return Some((target, format!("{hh:02}:{mm:02}")));
            }
            return None;
        }
    }

    let normalized = trimmed.replace('T', " ");
    let mut parts = normalized.split_whitespace();
    let date_part = parts.next()?;
    let time_part = parts.next().unwrap_or("09:00");
    let mut d_iter = date_part.split('-');
    let year = d_iter.next()?.parse::<i32>().ok()?;
    let month = d_iter.next()?.parse::<u8>().ok()?;
    let day = d_iter.next()?.parse::<u8>().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || !(1970..=2100).contains(&year) {
        return None;
    }
    let (hh_str, mm_str) = time_part.split_once(':')?;
    let hh = hh_str.parse::<u8>().ok()?;
    let mm = mm_str.parse::<u8>().ok()?;
    if hh >= 24 || mm >= 60 {
        return None;
    }
    let target = ymd_hms_to_unix_secs(year, month, day, hh, mm, 0);
    Some((target, format_epoch_due_label(target, now_epoch_secs)))
}

pub fn ymd_hms_to_unix_secs(year: i32, month: u8, day: u8, hour: u8, min: u8, sec: u8) -> i64 {
    let mut y = year as i64;
    let m = month as i64;
    let d = day as i64;
    y -= if m <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days * 86_400 + (hour as i64) * 3600 + (min as i64) * 60 + (sec as i64)
}

pub fn unix_secs_to_ymd_hms(epoch: i64) -> (i32, u8, u8, u8, u8, u8) {
    let days = epoch.div_euclid(86_400);
    let rem_secs = epoch.rem_euclid(86_400);
    let hour = (rem_secs / 3600) as u8;
    let min = ((rem_secs % 3600) / 60) as u8;
    let sec = (rem_secs % 60) as u8;

    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year as i32, m as u8, d as u8, hour, min, sec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_relative_today_and_full_date_due_inputs() {
        let now_ymd = (2026, 12, 16, 20, 0, 0);
        let now = ymd_hms_to_unix_secs(2026, 12, 16, 20, 0, 0);

        let (e30, l30) = parse_due_input("+30m", now_ymd, now).expect("+30m");
        assert_eq!(e30, now + 1800);
        assert_eq!(l30, "20:30");

        let (e_today, l_today) = parse_due_input("21:45", now_ymd, now).expect("HH:MM");
        assert_eq!(e_today, ymd_hms_to_unix_secs(2026, 12, 16, 21, 45, 0));
        assert_eq!(l_today, "21:45");

        let (e_tom, l_tom) =
            parse_due_input("2026-12-17 09:00", now_ymd, now).expect("YYYY-MM-DD HH:MM");
        assert_eq!(e_tom, ymd_hms_to_unix_secs(2026, 12, 17, 9, 0, 0));
        assert_eq!(l_tom, "Dec 17 09:00");
    }

    #[test]
    fn check_due_fires_once_and_snooze_rearms() {
        let now = ymd_hms_to_unix_secs(2026, 12, 16, 21, 0, 0);
        let mut list = TodoList::default();
        let id = list
            .add("Submit report".into(), Some(now - 5), "20:59".into())
            .unwrap();

        let fired = list.check_due(now);
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].id, id);
        assert!(list.check_due(now + 1).is_empty());

        assert!(list.snooze_by_id(id, 600, now));
        assert!(list.has_pending_due_checks());
        assert!(list.check_due(now + 599).is_empty());
        assert_eq!(list.check_due(now + 600).len(), 1);
    }

    #[test]
    fn urgency_classifies_overdue_due_soon_and_upcoming() {
        let now = ymd_hms_to_unix_secs(2026, 12, 16, 21, 0, 0);
        let overdue = TodoItem {
            id: 1,
            title: "A".into(),
            completed: false,
            due_epoch_secs: Some(now - 10),
            due_label: "20:59".into(),
            alerted: false,
        };
        assert_eq!(item_due_badge(&overdue, now), ("Overdue".into(), DueUrgency::Overdue));

        let soon = TodoItem {
            id: 2,
            title: "B".into(),
            completed: false,
            due_epoch_secs: Some(now + 1500),
            due_label: "21:25".into(),
            alerted: false,
        };
        assert_eq!(item_due_badge(&soon, now), ("in 25m".into(), DueUrgency::DueSoon));
    }
}
