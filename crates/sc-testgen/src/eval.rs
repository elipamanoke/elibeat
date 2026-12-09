//! Beat-tracking evaluation metrics.

use serde::Serialize;

/// Standard tolerance window for beat F-measure (MIREX / mir_eval default).
pub const DEFAULT_TOLERANCE_S: f64 = 0.07;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct FMeasure {
    pub precision: f64,
    pub recall: f64,
    pub f: f64,
    pub matched: usize,
    pub n_est: usize,
    pub n_ref: usize,
}

/// One-to-one greedy matching of estimated to reference events within ±tol.
pub fn f_measure(reference: &[f64], estimated: &[f64], tol: f64) -> FMeasure {
    let mut used = vec![false; estimated.len()];
    let mut matched = 0;
    let mut j0 = 0;
    for &r in reference {
        while j0 < estimated.len() && estimated[j0] < r - tol {
            j0 += 1;
        }
        let mut best: Option<(usize, f64)> = None;
        let mut j = j0;
        while j < estimated.len() && estimated[j] <= r + tol {
            if !used[j] {
                let d = (estimated[j] - r).abs();
                if best.is_none_or(|(_, bd)| d < bd) {
                    best = Some((j, d));
                }
            }
            j += 1;
        }
        if let Some((j, _)) = best {
            used[j] = true;
            matched += 1;
        }
    }
    let p = if estimated.is_empty() {
        0.0
    } else {
        matched as f64 / estimated.len() as f64
    };
    let r = if reference.is_empty() {
        0.0
    } else {
        matched as f64 / reference.len() as f64
    };
    let f = if p + r > 0.0 {
        2.0 * p * r / (p + r)
    } else {
        0.0
    };
    FMeasure {
        precision: p,
        recall: r,
        f,
        matched,
        n_est: estimated.len(),
        n_ref: reference.len(),
    }
}

/// Phase error statistics: for every estimated beat, signed distance to the
/// nearest reference beat, expressed as a fraction of the local beat period.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct PhaseStats {
    pub mean_abs_ms: f64,
    pub p95_abs_ms: f64,
    pub max_abs_ms: f64,
    pub mean_signed_ms: f64,
    pub n: usize,
}

pub fn phase_stats(reference: &[f64], estimated: &[f64]) -> PhaseStats {
    let mut errs: Vec<f64> = Vec::with_capacity(estimated.len());
    for &e in estimated {
        // binary search nearest reference
        let idx = reference.partition_point(|&r| r < e);
        let mut best = f64::INFINITY;
        for k in [
            idx.saturating_sub(1),
            idx.min(reference.len().saturating_sub(1)),
        ] {
            if let Some(&r) = reference.get(k) {
                let d = e - r;
                if d.abs() < best.abs() {
                    best = d;
                }
            }
        }
        if best.is_finite() {
            errs.push(best * 1000.0);
        }
    }
    if errs.is_empty() {
        return PhaseStats {
            mean_abs_ms: f64::NAN,
            p95_abs_ms: f64::NAN,
            max_abs_ms: f64::NAN,
            mean_signed_ms: f64::NAN,
            n: 0,
        };
    }
    let mut abs: Vec<f64> = errs.iter().map(|e| e.abs()).collect();
    abs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let n = abs.len();
    PhaseStats {
        mean_abs_ms: abs.iter().sum::<f64>() / n as f64,
        p95_abs_ms: abs[((n as f64 * 0.95) as usize).min(n - 1)],
        max_abs_ms: abs[n - 1],
        mean_signed_ms: errs.iter().sum::<f64>() / n as f64,
        n,
    }
}

/// Restrict a sorted time list to [t0, t1).
pub fn window(times: &[f64], t0: f64, t1: f64) -> Vec<f64> {
    times
        .iter()
        .copied()
        .filter(|&t| t >= t0 && t < t1)
        .collect()
}

/// Parse a beat annotation file: one beat per line, "time [beat-in-bar]".
/// Accepts whitespace or comma separation; lines starting with '#' are ignored.
pub fn parse_annotation(text: &str) -> Vec<(f64, Option<u8>)> {
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .filter_map(|l| {
            let mut it = l
                .split(|c: char| c.is_whitespace() || c == ',')
                .filter(|s| !s.is_empty());
            let t: f64 = it.next()?.parse().ok()?;
            let b = it
                .next()
                .and_then(|s| s.parse::<f64>().ok())
                .map(|v| v as u8);
            Some((t, b))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perfect_and_offset() {
        let r: Vec<f64> = (0..10).map(|i| i as f64 * 0.5).collect();
        assert_eq!(f_measure(&r, &r, 0.07).f, 1.0);
        let shifted: Vec<f64> = r.iter().map(|t| t + 0.1).collect();
        assert_eq!(f_measure(&r, &shifted, 0.07).f, 0.0);
        let ps = phase_stats(&r, &r.iter().map(|t| t + 0.01).collect::<Vec<_>>());
        assert!((ps.mean_signed_ms - 10.0).abs() < 1e-6);
    }

    #[test]
    fn annotation_parse() {
        let a = parse_annotation("# c\n0.5 1\n1.0\t2\n1.5,3\n");
        assert_eq!(a, vec![(0.5, Some(1)), (1.0, Some(2)), (1.5, Some(3))]);
    }
}
