//! Summaries of benchmark samples.
use serde_json::{Value, json};

/// Linear interpolation between the closest ranks of sorted values.
fn quantile(sorted: &[f64], fraction: f64) -> f64 {
    let position = fraction * (sorted.len() - 1) as f64;
    let below = position.floor() as usize;
    let above = position.ceil() as usize;
    sorted[below] + (sorted[above] - sorted[below]) * (position - below as f64)
}

/// Distribution-free confidence interval of the median, from order statistics:
/// the number of samples below the median is Binomial(n, 1/2). `None` when the
/// sample is too small to reach 95% coverage.
fn median_interval_95(sorted: &[f64]) -> Option<(f64, f64)> {
    let count = sorted.len();
    let mut probability = 0.5_f64.powi(i32::try_from(count).ok()?);
    let mut cumulative = 0.0;
    let mut trimmed = 0;
    for below in 0..count / 2 {
        cumulative += probability;
        if cumulative > 0.025 {
            break;
        }
        trimmed = below + 1;
        probability *= (count - below) as f64 / (below + 1) as f64;
    }
    (trimmed > 0).then(|| (sorted[trimmed - 1], sorted[count - trimmed]))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Summary {
    pub samples: usize,
    pub median: f64,
    pub minimum: f64,
    pub p25: f64,
    pub p75: f64,
    pub maximum: f64,
    pub median_interval_95: Option<(f64, f64)>,
}

impl Summary {
    pub(crate) fn of(values: &[f64]) -> Option<Self> {
        let mut sorted = values.to_vec();
        sorted.sort_by(f64::total_cmp);
        Some(Self {
            samples: sorted.len(),
            minimum: *sorted.first()?,
            maximum: *sorted.last()?,
            median: quantile(&sorted, 0.5),
            p25: quantile(&sorted, 0.25),
            p75: quantile(&sorted, 0.75),
            median_interval_95: median_interval_95(&sorted),
        })
    }

    pub(crate) fn to_json(self) -> Value {
        json!({
            "samples": self.samples,
            "median": self.median,
            "min": self.minimum,
            "p25": self.p25,
            "p75": self.p75,
            "max": self.maximum,
            "median_ci95": self.median_interval_95.map(|(low, high)| [low, high]),
        })
    }
}

pub(crate) fn geometric_mean(values: &[f64]) -> Option<f64> {
    if values.is_empty() || values.iter().any(|value| *value <= 0.0) {
        return None;
    }
    Some((values.iter().map(|value| value.ln()).sum::<f64>() / values.len() as f64).exp())
}

#[cfg(test)]
mod tests {
    use super::{Summary, geometric_mean};

    #[test]
    fn summary_interpolates_quartiles_of_unsorted_samples() {
        let summary = Summary::of(&[4.0, 1.0, 3.0, 2.0]).unwrap();
        assert_eq!(
            (summary.minimum, summary.p25, summary.median, summary.p75),
            (1.0, 1.75, 2.5, 3.25)
        );
        assert_eq!(summary.maximum, 4.0);
        assert_eq!(Summary::of(&[]), None);
    }

    #[test]
    fn median_interval_uses_binomial_order_statistics() {
        let interval = |count: u32| {
            let values: Vec<f64> = (1..=count).map(f64::from).collect();
            Summary::of(&values).unwrap().median_interval_95
        };
        assert_eq!(interval(5), None);
        assert_eq!(interval(6), Some((1.0, 6.0)));
        assert_eq!(interval(10), Some((2.0, 9.0)));
        assert_eq!(interval(20), Some((6.0, 15.0)));
    }

    #[test]
    fn geometric_mean_needs_positive_values() {
        assert!((geometric_mean(&[1.0, 4.0]).unwrap() - 2.0).abs() < 1e-12);
        assert_eq!(geometric_mean(&[]), None);
        assert_eq!(geometric_mean(&[2.0, 0.0]), None);
    }
}
