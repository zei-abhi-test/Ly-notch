#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalendarDate {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl Default for CalendarDate {
    fn default() -> Self {
        Self {
            year: 2026,
            month: 1,
            day: 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalendarView {
    pub year: i32,
    pub month: u8,
}

impl From<CalendarDate> for CalendarView {
    fn from(d: CalendarDate) -> Self {
        Self {
            year: d.year,
            month: d.month,
        }
    }
}

impl CalendarView {
    pub fn prev_month(&mut self) {
        if self.month <= 1 {
            self.month = 12;
            self.year -= 1;
        } else {
            self.month -= 1;
        }
    }

    pub fn next_month(&mut self) {
        if self.month >= 12 {
            self.month = 1;
            self.year += 1;
        } else {
            self.month += 1;
        }
    }

    pub fn month_label(self) -> String {
        let name = match self.month {
            1 => "January",
            2 => "February",
            3 => "March",
            4 => "April",
            5 => "May",
            6 => "June",
            7 => "July",
            8 => "August",
            9 => "September",
            10 => "October",
            11 => "November",
            12 => "December",
            _ => "Month",
        };
        format!("{name} {}", self.year)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalendarCell {
    pub day: u8,
    pub is_current_month: bool,
    pub is_today: bool,
}

pub fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

pub fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// Sakamoto's algorithm mapped to `0 = Monday .. 6 = Sunday`.
pub fn monday_based_weekday(year: i32, month: u8, day: u8) -> u8 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let m = month.clamp(1, 12) as i32;
    let y = if m < 3 { year - 1 } else { year };
    let sun_zero = (y + y / 4 - y / 100 + y / 400 + T[(m - 1) as usize] + day as i32) % 7;
    let sun_zero = ((sun_zero + 7) % 7) as u8;
    (sun_zero + 6) % 7
}

pub fn build_month_cells(view: CalendarView, today: CalendarDate) -> Vec<CalendarCell> {
    let lead = monday_based_weekday(view.year, view.month, 1) as usize;
    let dim = days_in_month(view.year, view.month) as usize;
    let total_slots = if lead + dim <= 35 { 35 } else { 42 };

    let mut prev_view = view;
    prev_view.prev_month();
    let prev_dim = days_in_month(prev_view.year, prev_view.month) as usize;

    let mut cells = Vec::with_capacity(total_slots);
    for idx in 0..total_slots {
        if idx < lead {
            let day = (prev_dim - (lead - 1 - idx)) as u8;
            cells.push(CalendarCell {
                day,
                is_current_month: false,
                is_today: false,
            });
        } else if idx < lead + dim {
            let day = (idx - lead + 1) as u8;
            cells.push(CalendarCell {
                day,
                is_current_month: true,
                is_today: view.year == today.year
                    && view.month == today.month
                    && day == today.day,
            });
        } else {
            let day = (idx - lead - dim + 1) as u8;
            cells.push(CalendarCell {
                day,
                is_current_month: false,
                is_today: false,
            });
        }
    }
    cells
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leap_years_weekdays_and_month_navigation_are_exact() {
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        // 2026-12-16 is a Wednesday -> Monday=0, Tuesday=1, Wednesday=2
        assert_eq!(monday_based_weekday(2026, 12, 16), 2);

        let mut view = CalendarView { year: 2026, month: 1 };
        view.prev_month();
        assert_eq!(view, CalendarView { year: 2025, month: 12 });
        view.next_month();
        assert_eq!(view, CalendarView { year: 2026, month: 1 });

        let cells = build_month_cells(
            CalendarView { year: 2026, month: 12 },
            CalendarDate { year: 2026, month: 12, day: 16 },
        );
        assert!(cells.len() == 35 || cells.len() == 42);
        let today_cells: Vec<_> = cells.iter().filter(|c| c.is_today).collect();
        assert_eq!(today_cells.len(), 1);
        assert_eq!(today_cells[0].day, 16);
    }
}
