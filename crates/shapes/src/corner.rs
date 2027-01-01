//! Corners that bend in slowly, as a squircle does, instead of all at once like a quarter of a circle.
//!
//! Each is a quarter of `|x|⁴ + |y|⁴ = 1` and begins `reach` away from where the two edges would meet.

/// How many times further such a corner reaches than the quarter of a circle that takes as much off.
pub const REACH: f32 = 1.841;

/// Half a corner as one curve, from an edge to the middle of the corner. The rest is its mirror image. Counted from
/// where the edges would meet, in parts of the reach: along the edge, and away from it.
const HALF: [(f32, f32); 4] = [(1.0, 0.0), (0.562, 0.0), (0.3182, 0.0), (0.1591, 0.1591)];

/// The same corner as what three boxes with elliptic corners have in common, for those who only know such boxes: the
/// two radii of each, in parts of the reach.
pub const ELLIPSES: [(f32, f32); 3] = [(0.8, 0.28), (0.55, 0.55), (0.28, 0.8)];

/// The points of the two curves that make a corner, along the one edge and along the other.
pub fn outline(reach: f32) -> [(f32, f32); 7] {
    let p = |i: usize| (HALF[i].0 * reach, HALF[i].1 * reach);
    let back = |i: usize| (HALF[i].1 * reach, HALF[i].0 * reach);
    [p(0), p(1), p(2), p(3), back(2), back(1), back(0)]
}

/// The radius of the circle that comes closest, in a box whose shorter side is twice `half`. What is as round as it can
/// be stays a circle.
pub fn circle(reach: f32, half: f32) -> f32 {
    if reach >= half {
        half
    } else {
        reach / REACH
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// How far the edge is from the inner end of the corner, in a direction between 0 and a quarter turn.
    fn wanted(t: f32) -> f32 {
        (t.cos().powi(4) + t.sin().powi(4)).powf(-0.25)
    }
    fn directions() -> impl Iterator<Item = f32> {
        (1..90).map(|d| (d as f32).to_radians())
    }
    #[test]
    fn the_curves_follow_the_squircle() {
        let o = outline(1.0);
        for half in [&o[..4], &o[3..]] {
            for i in 0..=40 {
                let (u, v) = (i as f32 / 40.0, 1.0 - i as f32 / 40.0);
                let k = [v * v * v, 3.0 * v * v * u, 3.0 * v * u * u, u * u * u];
                let (x, y) = half.iter().zip(k).fold((1.0, 1.0), |a, (p, k)| (a.0 - p.0 * k, a.1 - p.1 * k));
                assert!((x.hypot(y) - wanted(y.atan2(x))).abs() < 0.002, "{x} {y}");
            }
        }
    }
    #[test]
    fn three_ellipses_come_close() {
        for t in directions() {
            let (s, c) = t.sin_cos();
            let edge = ELLIPSES.iter().map(|(a, b)| {
                // Where a ray from the inner end meets the ellipse, if it does so in its corner.
                let (x, y) = (1.0 - a, 1.0 - b);
                let (p, q, r) = ((c / a).powi(2) + (s / b).powi(2), c * x / (a * a) + s * y / (b * b), (x / a).powi(2) + (y / b).powi(2) - 1.0);
                let straight = (1.0 / c).min(1.0 / s);
                let far = (q + (q * q - p * r).max(0.0).sqrt()) / p;
                if q * q >= p * r && far * c > x && far * s > y {
                    far.min(straight)
                } else {
                    straight
                }
            });
            let d = edge.fold(f32::MAX, f32::min) - wanted(t);
            assert!(d.abs() < 0.007, "{d} at {t}");
        }
    }
    #[test]
    fn a_capsule_stays_one() {
        assert_eq!(circle(12.0, 12.0), 12.0);
        assert_eq!(circle(99.0, 12.0), 12.0);
        let r = circle(18.0, 40.0);
        // As much is gone in the middle of the corner.
        let (squircle, round) = (outline(18.0)[3].0, r * (1.0 - std::f32::consts::FRAC_1_SQRT_2));
        assert!((squircle - round).abs() < 0.01, "{squircle} {round}");
    }
}
