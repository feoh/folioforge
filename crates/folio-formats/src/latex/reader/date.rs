//! The date `\today` stands for.
use crate::clock;

/// The current UTC date, or the one set by `SOURCE_DATE_EPOCH`.
pub(super) fn today() -> String {
    let (year, month, day) = clock::civil_date((clock::now().as_secs() / 86_400) as i64);
    format!("{year:04}-{month:02}-{day:02}")
}
