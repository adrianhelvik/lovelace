//! A value that changes over time, for automation.

/// Breakpoints of `(seconds, value)`, in time order. Between two points the
/// value moves in a straight line. Before the first point and after the last
/// one it holds. An empty curve is `0.0` everywhere, which is the "no change"
/// value of every curve in a [`crate::VocalEdit`].
#[derive(Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(transparent))]
pub struct Curve(pub Vec<(f64, f32)>);

impl Curve {
    /// A curve that holds `value` for the whole take.
    pub fn constant(value: f32) -> Self {
        Self(vec![(0.0, value)])
    }

    /// The value at `seconds`.
    pub fn at(&self, seconds: f64) -> f32 {
        let points = &self.0;
        // Eased curves can contain thousands of points and a phonetic score
        // reads each curve every millisecond. Find the left edge of a step.
        let right = points.partition_point(|&(time, _)| time < seconds);
        if right == 0 {
            return points.first().map_or(0.0, |&(_, value)| value);
        }
        let (t0, v0) = points[right - 1];
        let Some(&(t1, v1)) = points.get(right) else {
            return v0;
        };
        let position = ((seconds - t0) / (t1 - t0)) as f32;
        v0 + (v1 - v0) * position
    }

    /// True when the curve is `0.0` at every time.
    pub fn is_zero(&self) -> bool {
        self.0.iter().all(|&(_, value)| value == 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_curve_is_zero() {
        assert_eq!(Curve::default().at(3.0), 0.0);
        assert!(Curve::default().is_zero());
    }

    #[test]
    fn a_constant_holds_everywhere() {
        let curve = Curve::constant(2.5);
        assert_eq!(curve.at(-1.0), 2.5);
        assert_eq!(curve.at(100.0), 2.5);
        assert!(!curve.is_zero());
    }

    #[test]
    fn points_join_with_straight_lines_and_hold_at_the_ends() {
        let curve = Curve(vec![(1.0, 0.0), (3.0, 4.0)]);
        assert_eq!(curve.at(0.0), 0.0);
        assert_eq!(curve.at(2.0), 2.0);
        assert_eq!(curve.at(2.5), 3.0);
        assert_eq!(curve.at(9.0), 4.0);
    }

    #[test]
    fn two_points_at_one_time_make_a_step() {
        let curve = Curve(vec![(0.0, 1.0), (2.0, 1.0), (2.0, 5.0)]);
        assert_eq!(curve.at(1.9), 1.0);
        assert_eq!(curve.at(2.0), 1.0);
        assert_eq!(curve.at(2.1), 5.0);
    }
}
