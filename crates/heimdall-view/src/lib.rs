//! What the screens say, whatever draws them: from the state of this phone and of the
//! connection to the texts, the badges, the panel and the order of the lists.
//!
//! Only pure functions, that also compile to WebAssembly: no files, clock, network or
//! Tokio. Whoever draws gives the time, as a [`text::Moment`] in the time zone of the
//! phone, and draws [`icons::Icon`] from its path.

pub mod ahead;
pub mod arrivals;
pub mod backups;
pub mod closing;
pub mod compare;
pub mod drive;
pub mod glance;
pub mod icons;
pub mod outlook;
pub mod pairing;
pub mod panel;
pub mod problem;
pub mod record;
pub mod restore;
pub mod setup;
pub mod shortcuts;
pub mod text;
