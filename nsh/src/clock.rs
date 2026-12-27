//! The device clock, in its own time zone.

use nsh_core::time::unix_ms;

use heimdall_view::text::Moment;

pub fn now() -> u64 {
    unix_ms() as u64
}

pub fn moment(ms: u64) -> Moment {
    let seconds = libc::time_t::try_from(ms / 1000).unwrap_or_default();
    // SAFETY: `tm` is plain data, for which all zeros is a valid value.
    let mut local: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are valid for the call, and `localtime_r` keeps neither.
    if unsafe { libc::localtime_r(&seconds, &mut local) }.is_null() {
        return Moment::default();
    }
    let part = |value: libc::c_int| u32::try_from(value).unwrap_or_default();
    Moment {
        year: local.tm_year + 1900,
        month: part(local.tm_mon) + 1,
        day: part(local.tm_mday),
        hour: part(local.tm_hour),
        minute: part(local.tm_min),
    }
}
