//! A check for tests that work grows in step with its input, also on a machine
//! that is slow or busy.

use std::time::{Duration, Instant};

/// No machine that runs the tests is this slow with linear work.
const CEILING: Duration = Duration::from_secs(120);

/// Run `work` on an input of `size`. If it takes longer than `limit`, a quarter
/// of the input has to take well over a sixteenth of the time, which quadratic
/// work does not.
pub(crate) fn assert_linear(name: &str, size: usize, limit: Duration, work: impl Fn(usize)) {
    assert_linear_times(name, size, limit, |size| {
        let start = Instant::now();
        work(size);
        start.elapsed()
    });
}

/// `time` tells how long the work on an input of a given size takes.
fn assert_linear_times(name: &str, size: usize, limit: Duration, time: impl Fn(usize) -> Duration) {
    let whole = time(size);
    if whole < limit {
        return;
    }
    assert!(whole < CEILING, "{name}: {whole:?}");
    // Other work on the machine can slow down either run, so try again once.
    let is_linear = |whole: Duration| whole < time(size / 4) * 8;
    assert!(
        is_linear(whole) || is_linear(time(size)),
        "{name}: {whole:?} for {size}, which grows faster than the input"
    );
}

/// These use made-up times, because a busy machine stretches real ones.
#[cfg(test)]
mod tests {
    use super::assert_linear_times;
    use std::time::Duration;

    const LIMIT: Duration = Duration::from_secs(10);

    #[test]
    fn slow_linear_work_passes() {
        assert_linear_times("linear", 40, LIMIT, |size| Duration::from_secs(size as u64));
    }

    #[test]
    fn quadratic_work_within_the_limit_passes() {
        assert_linear_times("quadratic", 40, LIMIT, |size| {
            Duration::from_millis((size * size) as u64)
        });
    }

    #[test]
    #[should_panic(expected = "grows faster than the input")]
    fn quadratic_work_over_the_limit_fails() {
        assert_linear_times("quadratic", 40, LIMIT, |size| {
            Duration::from_millis((size * size * 10) as u64)
        });
    }

    #[test]
    #[should_panic(expected = "linear: 200s")]
    fn linear_work_over_the_ceiling_fails() {
        assert_linear_times("linear", 40, LIMIT, |size| {
            Duration::from_secs(size as u64 * 5)
        });
    }
}
