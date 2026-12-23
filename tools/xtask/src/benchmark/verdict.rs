//! When a run may be called final, and whether it meets the targets of
//! `docs/design.md`. Every number here is fixed: none can be set from outside.
use super::statistics::geometric_mean;
use serde_json::{Value, json};

pub(crate) const MINIMUM_THROUGHPUT_SPEEDUP: f64 = 2.0;
pub(crate) const MAXIMUM_LARGE_RSS_RATIO: f64 = 0.60;
pub(crate) const FINAL_SAMPLES: usize = 10;
pub(crate) const FINAL_WARMUPS: usize = 2;
/// One-minute load average above which the machine counts as busy before a run.
const MAXIMUM_START_LOAD: f64 = 2.0;
/// At the end the load includes the harness's own converter process.
const MAXIMUM_END_LOAD: f64 = 3.0;

pub(crate) struct Circumstances {
    pub smoke: bool,
    pub dirty_at_start: bool,
    pub dirty_at_end: bool,
    pub commit_changed: bool,
    pub load_at_start: f64,
    pub load_at_end: f64,
    pub samples: usize,
    pub warmups: usize,
    /// The candidate was given with `--folioforge` instead of built by the run.
    pub external_binary: bool,
    /// Environment variables that change how cargo builds the candidate.
    pub build_overrides: Vec<String>,
}

/// Why a run cannot be recorded as final. Empty for a final run.
pub(crate) fn provisional_reasons(run: &Circumstances) -> Vec<String> {
    let mut reasons = Vec::new();
    if run.smoke {
        reasons.push("smoke mode".to_owned());
    }
    if run.dirty_at_start || run.dirty_at_end {
        reasons.push("the working tree is dirty".to_owned());
    }
    if run.commit_changed {
        reasons.push("HEAD moved during the run".to_owned());
    }
    for (when, load, limit) in [
        ("start", run.load_at_start, MAXIMUM_START_LOAD),
        ("end", run.load_at_end, MAXIMUM_END_LOAD),
    ] {
        if load > limit {
            reasons.push(format!("load at {when} was {load:.2}, above {limit:.2}"));
        }
    }
    if run.samples < FINAL_SAMPLES || run.warmups < FINAL_WARMUPS {
        reasons.push(format!(
            "fewer than {FINAL_SAMPLES} samples or {FINAL_WARMUPS} warmups"
        ));
    }
    if run.external_binary {
        reasons.push("the candidate binary was not built from this tree by this run".to_owned());
    }
    if !run.build_overrides.is_empty() {
        reasons.push(format!(
            "build settings overridden by {}",
            run.build_overrides.join(", ")
        ));
    }
    reasons
}

/// One manifest route, as far as the targets care.
pub(crate) struct TargetRoute {
    pub id: String,
    pub large: bool,
    /// Throughput ratio and peak-RSS ratio, candidate over reference for RSS.
    /// `None` when the route has no validated measurement.
    pub ratios: Option<(f64, f64)>,
}

/// A target over the frozen routes: it cannot pass while any of them lacks a
/// validated measurement. The value is still reported over those that have one.
fn route_target(
    limit: f64,
    value: Option<f64>,
    meets: bool,
    measured: usize,
    unmet: &[&str],
) -> Value {
    json!({
        "verdict": if meets && unmet.is_empty() && measured > 0 { "pass" } else { "fail" },
        "limit": limit,
        "value_over_validated_routes": value,
        "validated_routes": measured,
        "routes_without_validated_measurement": unmet,
    })
}

pub(crate) fn targets(routes: &[TargetRoute], candidate_bytes: u64, reference_bytes: u64) -> Value {
    let unmet = |large_only: bool| -> Vec<&str> {
        routes
            .iter()
            .filter(|route| (route.large || !large_only) && route.ratios.is_none())
            .map(|route| route.id.as_str())
            .collect()
    };
    let speedups: Vec<f64> = routes
        .iter()
        .filter_map(|route| route.ratios.map(|ratios| ratios.0))
        .collect();
    let large_rss: Vec<f64> = routes
        .iter()
        .filter(|route| route.large)
        .filter_map(|route| route.ratios.map(|ratios| ratios.1))
        .collect();
    let speedup = geometric_mean(&speedups);
    let worst_rss = large_rss.iter().copied().reduce(f64::max);
    json!({
        "throughput_geometric_mean_speedup": route_target(
            MINIMUM_THROUGHPUT_SPEEDUP,
            speedup,
            speedup.is_some_and(|value| value >= MINIMUM_THROUGHPUT_SPEEDUP),
            speedups.len(),
            &unmet(false),
        ),
        "worst_large_native_rss_ratio": route_target(
            MAXIMUM_LARGE_RSS_RATIO,
            worst_rss,
            worst_rss.is_some_and(|value| value <= MAXIMUM_LARGE_RSS_RATIO),
            large_rss.len(),
            &unmet(true),
        ),
        "installed_size": {
            "verdict": if candidate_bytes < reference_bytes { "pass" } else { "fail" },
            "candidate_bytes": candidate_bytes,
            "reference_bytes": reference_bytes,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::{Circumstances, TargetRoute, provisional_reasons, targets};

    fn quiet_run() -> Circumstances {
        Circumstances {
            smoke: false,
            dirty_at_start: false,
            dirty_at_end: false,
            commit_changed: false,
            load_at_start: 0.5,
            load_at_end: 1.4,
            samples: 10,
            warmups: 2,
            external_binary: false,
            build_overrides: Vec::new(),
        }
    }

    #[test]
    fn a_quiet_clean_full_run_is_final() {
        assert!(provisional_reasons(&quiet_run()).is_empty());
    }

    #[test]
    fn each_refusal_rule_alone_makes_a_run_provisional() {
        let changes: [fn(&mut Circumstances); 10] = [
            |run| run.smoke = true,
            |run| run.dirty_at_start = true,
            |run| run.dirty_at_end = true,
            |run| run.commit_changed = true,
            |run| run.load_at_start = 2.01,
            |run| run.load_at_end = 3.01,
            |run| run.samples = 9,
            |run| run.warmups = 1,
            |run| run.external_binary = true,
            |run| run.build_overrides.push("RUSTFLAGS".to_owned()),
        ];
        for (index, change) in changes.iter().enumerate() {
            let mut run = quiet_run();
            change(&mut run);
            assert_eq!(provisional_reasons(&run).len(), 1, "rule {index}");
        }
    }

    fn route(id: &str, large: bool, ratios: Option<(f64, f64)>) -> TargetRoute {
        TargetRoute {
            id: id.to_owned(),
            large,
            ratios,
        }
    }

    #[test]
    fn targets_pass_at_their_limits_and_use_the_worst_large_rss() {
        let report = targets(
            &[
                route("small", false, Some((1.0, 0.9))),
                route("large", true, Some((4.0, 0.6))),
            ],
            1,
            2,
        );
        let speed = &report["throughput_geometric_mean_speedup"];
        assert_eq!(speed["verdict"], "pass");
        let rss = &report["worst_large_native_rss_ratio"];
        assert_eq!(rss["verdict"], "pass");
        assert_eq!(rss["value_over_validated_routes"], 0.6);
        assert_eq!(report["installed_size"]["verdict"], "pass");
    }

    #[test]
    fn a_route_without_a_validated_measurement_fails_the_route_targets() {
        let report = targets(
            &[
                route("fast", true, Some((10.0, 0.1))),
                route("broken", true, None),
            ],
            2,
            2,
        );
        for key in [
            "throughput_geometric_mean_speedup",
            "worst_large_native_rss_ratio",
        ] {
            assert_eq!(report[key]["verdict"], "fail");
            assert_eq!(
                report[key]["routes_without_validated_measurement"][0],
                "broken"
            );
        }
        assert_eq!(report["installed_size"]["verdict"], "fail");
    }

    #[test]
    fn nothing_measured_is_a_failure_not_a_pass() {
        let report = targets(&[], 1, 2);
        assert_eq!(
            report["throughput_geometric_mean_speedup"]["verdict"],
            "fail"
        );
        assert_eq!(report["worst_large_native_rss_ratio"]["verdict"], "fail");
    }
}
