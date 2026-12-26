//! The device clock, in its own time zone.

use js_sys::Date;

use crate::text::Moment;

pub fn now() -> u64 {
    Date::now() as u64
}

pub fn moment(ms: u64) -> Moment {
    let date = Date::new(&(ms as f64).into());
    Moment {
        year: i32::try_from(date.get_full_year()).unwrap_or(i32::MAX),
        month: date.get_month() + 1,
        day: date.get_date(),
        hour: date.get_hours(),
        minute: date.get_minutes(),
    }
}
