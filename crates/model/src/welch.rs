// SPDX-License-Identifier: GPL-3.0-or-later
//! Welch's t-test from the mean, standard deviation and count of each side
//! (B. L. Welch, Biometrika 34, 1947): how far apart two means have to be
//! before runs that vary this much can tell them apart.

/// Two-sided error rate: nothing changed, yet a difference is called, in
/// about 5 of 100 comparisons.
pub const ALPHA: f64 = 0.05;

/// What Welch's test needs of two sides: the variance of the difference of the means and its degrees of
/// freedom (Welch-Satterthwaite).
fn combine((sd_a, n_a): (f64, u64), (sd_b, n_b): (f64, u64)) -> Option<(f64, f64)> {
    if n_a < 2 || n_b < 2 || !sd_a.is_finite() || !sd_b.is_finite() {
        return None;
    }
    let (va, vb) = (sd_a * sd_a / n_a as f64, sd_b * sd_b / n_b as f64);
    let var = va + vb;
    if var <= 0.0 {
        return Some((0.0, 1.0));
    }
    // As shares of the total, so tiny variances do not underflow when squared.
    let (sa, sb) = (va / var, vb / var);
    let df = 1.0 / (sa * sa / (n_a - 1) as f64 + sb * sb / (n_b - 1) as f64);
    var.is_finite().then_some((var, df))
}

/// Half the width of the 95 % confidence interval of `mean B - mean A`, in
/// the metric's own unit, from `(standard deviation, runs)` of each side. 0
/// when neither side varies; `None` when a side has fewer than two values or a
/// value is not finite.
pub fn half_width(a: (f64, u64), b: (f64, u64)) -> Option<f64> {
    let (var, df) = combine(a, b)?;
    Some(t_critical(df) * var.sqrt())
}

/// How often runs that vary this much differ by `delta` or more when nothing
/// changed. `None` as in [`half_width`].
pub fn p_value(delta: f64, a: (f64, u64), b: (f64, u64)) -> Option<f64> {
    let (var, df) = combine(a, b)?;
    if var <= 0.0 {
        return Some(if delta == 0.0 { 1.0 } else { 0.0 });
    }
    Some(two_sided_p(delta.abs() / var.sqrt(), df))
}

/// The `t` that Student's distribution with `df` degrees of freedom exceeds
/// (either sign) with probability [`ALPHA`]. `df` is at least 1 here.
fn t_critical(df: f64) -> f64 {
    let (mut lo, mut hi) = (0.0_f64, 20.0_f64); // 12.7 at df = 1
    for _ in 0..60 {
        let mid = (lo + hi) / 2.0;
        if two_sided_p(mid, df) > ALPHA { lo = mid } else { hi = mid }
    }
    (lo + hi) / 2.0
}

/// P(|T| > t): the regularized incomplete beta function I_x(df/2, 1/2) at
/// x = df / (df + t^2).
fn two_sided_p(t: f64, df: f64) -> f64 {
    let (a, b, x) = (df / 2.0, 0.5, df / (df + t * t));
    if x >= 1.0 {
        return 1.0;
    }
    let front = (ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + a * x.ln() + b * (1.0 - x).ln()).exp();
    // The continued fraction converges fast on one side of the mean only.
    if x < (a + 1.0) / (a + b + 2.0) {
        front * beta_fraction(a, b, x) / a
    } else {
        1.0 - front * beta_fraction(b, a, 1.0 - x) / b
    }
}

/// Continued fraction of the incomplete beta function (NIST DLMF 8.17.22),
/// evaluated with Lentz's method.
fn beta_fraction(a: f64, b: f64, x: f64) -> f64 {
    let keep = |v: f64| if v.abs() < 1e-300 { 1e-300 } else { v };
    let (mut c, mut d) = (1.0, 1.0 / keep(1.0 - (a + b) * x / (a + 1.0)));
    let mut out = d;
    for m in 1..500 {
        let m = f64::from(m);
        let even = m * (b - m) * x / ((a + 2.0 * m - 1.0) * (a + 2.0 * m));
        let odd = -(a + m) * (a + b + m) * x / ((a + 2.0 * m) * (a + 2.0 * m + 1.0));
        for k in [even, odd] {
            d = 1.0 / keep(1.0 + k * d);
            c = keep(1.0 + k / c);
            out *= d * c;
        }
        if (d * c - 1.0).abs() < 1e-15 {
            break;
        }
    }
    out
}

/// ln(Gamma(z)) for z > 0: Stirling's series (NIST DLMF 5.11.1) above 10,
/// reached with Gamma(z + 1) = z Gamma(z).
fn ln_gamma(mut z: f64) -> f64 {
    let mut shift = 0.0;
    while z < 10.0 {
        shift += z.ln();
        z += 1.0;
    }
    let z2 = z * z;
    let series = (1.0 / 12.0 - (1.0 / 360.0 - (1.0 / 1260.0 - 1.0 / (1680.0 * z2)) / z2) / z2) / z;
    (z - 0.5) * z.ln() - z + 0.5 * (2.0 * std::f64::consts::PI).ln() + series - shift
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn critical_values_match_the_published_table() {
        // Two-sided 95 % of Student's t (NIST/SEMATECH e-Handbook 1.3.6.7.2).
        for (df, t) in [(1.0, 12.706), (2.0, 4.303), (3.0, 3.182), (4.0, 2.776), (5.0, 2.571), (8.0, 2.306), (10.0, 2.228), (30.0, 2.042), (100.0, 1.984)] {
            assert!((t_critical(df) - t).abs() < 6e-4, "df {df}: {}", t_critical(df));
        }
    }

    #[test]
    fn half_widths_with_fractional_degrees_of_freedom() {
        // Computed apart from this code, from the t density integrated numerically.
        for (a, b, half) in [
            ((0.9312, 3), (1.2045, 3), 2.502_77),     // df 3.76
            ((4.5, 3), (1.25, 8), 10.759_735),        // df 2.12
            ((2.1, 10), (1.9, 12), 1.806_398),        // df 18.44
            ((3.0, 60), (0.5, 60), 0.784_808),        // df 62.28
        ] {
            let got = half_width(a, b).unwrap();
            assert!((got - half).abs() < 2e-6, "{a:?} {b:?}: {got}");
            assert_eq!(half_width(b, a), Some(got), "the same from either side");
        }
    }

    #[test]
    fn the_p_value_is_5_percent_at_the_end_of_the_range() {
        for (a, b) in [((0.9312, 3), (1.2045, 3)), ((4.5, 3), (1.25, 8)), ((2.1, 10), (1.9, 12))] {
            let half = half_width(a, b).unwrap();
            assert!((p_value(half, a, b).unwrap() - ALPHA).abs() < 1e-9 && p_value(-half * 1.01, a, b).unwrap() < ALPHA);
        }
        assert_eq!((p_value(0.0, (0.0, 3), (0.0, 3)), p_value(0.1, (0.0, 3), (0.0, 3))), (Some(1.0), Some(0.0)));
        assert_eq!(p_value(1.0, (1.0, 1), (1.0, 5)), None);
    }

    #[test]
    fn sides_that_do_not_vary_or_are_too_small() {
        assert_eq!(half_width((0.0, 3), (0.0, 5)), Some(0.0));
        assert_eq!(half_width((1.0, 1), (1.0, 5)), None);
        assert_eq!(half_width((f64::NAN, 3), (1.0, 3)), None);
        // One side only: the other side's own one-sample interval.
        let one = half_width((2.0, 4), (0.0, 9)).unwrap();
        assert!((one - t_critical(3.0)).abs() < 1e-9, "{one}");
        assert!(half_width((1e-200, 3), (1e-160, 3)).unwrap() >= 0.0);
        assert_eq!(half_width((1e200, 3), (1.0, 3)), None);
    }
}
