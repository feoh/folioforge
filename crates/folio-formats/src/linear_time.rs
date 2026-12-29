//! A check for tests that work grows in step with its input, also on a machine
//! that is slow or busy.

use std::time::{Duration, Instant};

/// No machine that runs the tests is this slow with linear work.
const CEILING: Duration = Duration::from_secs(120);

/// Run `work` on an input of `size`. If it takes longer than `limit`, a quarter
/// of the input has to take well over a sixteenth of the time, which quadratic
/// work does not.
pub(crate) fn assert_linear(name: &str, size: usize, limit: Duration, work: impl Fn(usize)) {
    let time = |size: usize| {
        let start = Instant::now();
        work(size);
        start.elapsed()
    };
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

#[cfg(test)]
mod tests {
    use super::assert_linear;
    use std::time::Duration;

    fn wait(milliseconds: usize) {
        std::thread::sleep(Duration::from_millis(milliseconds as u64));
    }

    #[test]
    fn slow_linear_work_passes() {
        assert_linear("linear", 40, Duration::ZERO, |size| wait(size * 5));
    }

    #[test]
    #[should_panic(expected = "grows faster than the input")]
    fn quadratic_work_over_the_limit_fails() {
        assert_linear("quadratic", 40, Duration::ZERO, |size| {
            wait(size * size / 4)
        });
    }
}
