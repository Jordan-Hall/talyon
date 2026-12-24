//! Where volume or a study sits on the chart, as fractions of the plot, so it
//! keeps its place when the window changes size.

use serde_json::{json, Value};

use super::json::num_opt;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartBox {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

const SNAP: f64 = 0.02;
const MIN_W: f64 = 70.0;
const MIN_H: f64 = 40.0;

fn round(v: f64) -> f64 {
    (v * 1e4).round() / 1e4
}

impl ChartBox {
    /// The strip along the bottom that volume has always had.
    pub const VOLUME: ChartBox = ChartBox {
        x: 0.0,
        y: 0.82,
        w: 1.0,
        h: 0.18,
    };

    /// Where a study lands when it leaves its own pane, clear of those already placed.
    pub fn first(others: usize) -> Self {
        Self {
            x: 0.3,
            y: round(0.06 + (others % 4) as f64 * 0.18),
            w: 0.68,
            h: 0.24,
        }
    }

    /// None when it is not one that fits on a chart.
    pub fn read(v: &Value) -> Option<Self> {
        let b = Self {
            x: num_opt(v, "x")?,
            y: num_opt(v, "y")?,
            w: num_opt(v, "w")?,
            h: num_opt(v, "h")?,
        };
        (b.w > 0.0
            && b.h > 0.0
            && b.x >= 0.0
            && b.y >= 0.0
            && b.x + b.w <= 1.001
            && b.y + b.h <= 1.001)
            .then_some(b)
    }

    pub fn to_json(self) -> Value {
        json!({ "x": self.x, "y": self.y, "w": self.w, "h": self.h })
    }

    /// After dragging "move", or the edges by compass point ("n", "se"). It never leaves the plot.
    pub fn drag(self, grip: &str, dx: f64, dy: f64, plot_w: f64, plot_h: f64) -> Self {
        if !(plot_w > 0.0) || !(plot_h > 0.0) {
            return self;
        }
        let (fx, fy) = (dx / plot_w, dy / plot_h);
        if grip == "move" {
            let place = |at: f64, by: f64, size: f64| {
                let v = (at + by).clamp(0.0, (1.0 - size).max(0.0));
                if v < SNAP {
                    0.0
                } else if v + size > 1.0 - SNAP {
                    1.0 - size
                } else {
                    v
                }
            };
            return Self {
                x: round(place(self.x, fx, self.w)),
                y: round(place(self.y, fy, self.h)),
                ..self
            };
        }
        let (min_w, min_h) = ((MIN_W / plot_w).min(1.0), (MIN_H / plot_h).min(1.0));
        let near = |v: f64| {
            if v < SNAP {
                0.0
            } else if v > 1.0 - SNAP {
                1.0
            } else {
                v
            }
        };
        let (mut l, mut r, mut t, mut b) = (self.x, self.x + self.w, self.y, self.y + self.h);
        if grip.contains('w') {
            l = near(l + fx).clamp(0.0, (r - min_w).max(0.0));
        }
        if grip.contains('e') {
            r = near(r + fx).clamp((l + min_w).min(1.0), 1.0);
        }
        if grip.contains('n') {
            t = near(t + fy).clamp(0.0, (b - min_h).max(0.0));
        }
        if grip.contains('s') {
            b = near(b + fy).clamp((t + min_h).min(1.0), 1.0);
        }
        Self {
            x: round(l),
            y: round(t),
            w: round(r - l),
            h: round(b - t),
        }
    }

    /// What a pointer would hold: an edge, a corner, "move" for the inside, or nothing.
    pub fn grip_at(self, x: f64, y: f64, plot_w: f64, plot_h: f64) -> Option<&'static str> {
        const REACH: f64 = 7.0;
        let (l, t, r, b) = (
            self.x * plot_w,
            self.y * plot_h,
            (self.x + self.w) * plot_w,
            (self.y + self.h) * plot_h,
        );
        if x < l - REACH || x > r + REACH || y < t - REACH || y > b + REACH {
            return None;
        }
        let near = |a: f64, b: f64| (a - b).abs() <= REACH;
        Some(match (near(y, t), near(y, b), near(x, l), near(x, r)) {
            (true, _, true, _) => "nw",
            (true, _, _, true) => "ne",
            (true, ..) => "n",
            (_, true, true, _) => "sw",
            (_, true, _, true) => "se",
            (_, true, ..) => "s",
            (_, _, true, _) => "w",
            (_, _, _, true) => "e",
            _ => "move",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_moves_and_stays_on_the_plot() {
        let b = ChartBox {
            x: 0.3,
            y: 0.3,
            w: 0.4,
            h: 0.3,
        };
        let m = b.drag("move", 100.0, -50.0, 1000.0, 500.0);
        assert_eq!((m.x, m.y, m.w, m.h), (0.4, 0.2, 0.4, 0.3));
        let far = b.drag("move", 9999.0, 9999.0, 1000.0, 500.0);
        assert_eq!((far.x, far.y), (0.6, 0.7));
        assert_eq!(b.drag("move", 5.0, 5.0, 0.0, 500.0), b);
    }

    #[test]
    fn an_edge_moves_alone_and_keeps_a_usable_size() {
        let b = ChartBox {
            x: 0.3,
            y: 0.3,
            w: 0.4,
            h: 0.3,
        };
        let e = b.drag("e", 100.0, 0.0, 1000.0, 500.0);
        assert_eq!((e.x, e.w), (0.3, 0.5));
        let small = b.drag("w", 900.0, 0.0, 1000.0, 500.0);
        assert!((small.w - 0.07).abs() < 1e-9);
        let n = b.drag("n", 0.0, -9999.0, 1000.0, 500.0);
        assert_eq!((n.y, n.h), (0.0, 0.6));
    }

    #[test]
    fn the_pointer_finds_edges_corners_and_the_inside() {
        let b = ChartBox {
            x: 0.2,
            y: 0.2,
            w: 0.6,
            h: 0.6,
        };
        let at = |x, y| b.grip_at(x, y, 1000.0, 1000.0);
        assert_eq!(
            (at(200.0, 200.0), at(500.0, 200.0), at(800.0, 800.0)),
            (Some("nw"), Some("n"), Some("se"))
        );
        assert_eq!((at(500.0, 500.0), at(10.0, 10.0)), (Some("move"), None));
    }

    #[test]
    fn a_saved_box_that_does_not_fit_is_dropped() {
        assert_eq!(
            ChartBox::read(&ChartBox::VOLUME.to_json()),
            Some(ChartBox::VOLUME)
        );
        for bad in [
            json!({"x":0.5,"y":0,"w":0.6,"h":0.1}),
            json!({"x":0,"y":0,"w":0,"h":0.1}),
            json!("x"),
            json!({"x":-1,"y":0,"w":1,"h":1}),
        ] {
            assert_eq!(ChartBox::read(&bad), None);
        }
    }
}
