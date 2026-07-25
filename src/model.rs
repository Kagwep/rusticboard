use std::sync::Arc;

use egui::{Color32, Pos2, Rect, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};

/// A freehand ink stroke (pen or highlighter).
#[derive(Clone, Serialize, Deserialize)]
pub struct InkStroke {
    pub points: Vec<Pos2>,
    pub color: Color32,
    pub width: f32,
    /// Per-point widths (world units) for velocity-sensitive pen ink.
    /// Empty (e.g. highlighter, files from older versions) = uniform `width`.
    #[serde(default)]
    pub widths: Vec<f32>,
}

impl InkStroke {
    /// Widest point of the stroke (`width` if uniform).
    pub fn max_width(&self) -> f32 {
        self.widths.iter().copied().fold(self.width, f32::max)
    }

    /// Half-width at a sample (falls back to the uniform `width`).
    fn half_width_at(&self, i: usize) -> f32 {
        self.widths.get(i).copied().unwrap_or(self.width) / 2.0
    }

    /// A new stroke made of the samples at `idx`, keeping colour and widths.
    fn slice(&self, idx: &[usize]) -> InkStroke {
        InkStroke {
            points: idx.iter().map(|&i| self.points[i]).collect(),
            color: self.color,
            width: self.width,
            widths: if self.widths.is_empty() {
                Vec::new()
            } else {
                idx.iter().map(|&i| self.widths[i]).collect()
            },
        }
    }

    /// Rub out every part of the stroke lying within `radius` of the swept
    /// segment `a`–`b`, returning whatever survives — which may be several
    /// pieces if the eraser cut through the middle, or nothing at all.
    ///
    /// This is an *area* eraser: it takes away only what it touches, rather
    /// than deleting the whole stroke on contact. Erasing along the sweep,
    /// not just at `b`, keeps a fast drag from skipping gaps between frames.
    pub fn erase_along(&self, a: Pos2, b: Pos2, radius: f32) -> Vec<InkStroke> {
        let erased: Vec<bool> = self
            .points
            .iter()
            .enumerate()
            .map(|(i, p)| dist_to_segment(*p, a, b) <= radius + self.half_width_at(i))
            .collect();
        if !erased.iter().any(|&e| e) {
            return vec![self.clone()];
        }

        let mut pieces = Vec::new();
        let mut run: Vec<usize> = Vec::new();
        for (i, &gone) in erased.iter().enumerate() {
            if gone {
                // A lone surviving sample would render as a stray dot; drop it.
                if run.len() >= 2 {
                    pieces.push(self.slice(&run));
                }
                run.clear();
            } else {
                run.push(i);
            }
        }
        if run.len() >= 2 {
            pieces.push(self.slice(&run));
        }
        pieces
    }

    /// Smooth frame-rate sampling artifacts into a rounded curve: a quadratic
    /// bezier through consecutive segment midpoints, with the raw sample as
    /// control point. Cuts corners into small arcs and never overshoots the
    /// hand's actual path. Widths are interpolated along the same curve.
    pub fn smoothed(&self) -> InkStroke {
        let n = self.points.len();
        if n < 3 {
            return self.clone();
        }
        let has_w = self.widths.len() == n;
        let w_at = |i: usize| if has_w { self.widths[i] } else { 0.0 };
        let mid = |a: Pos2, b: Pos2| pos2((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);

        let mut pts: Vec<Pos2> = Vec::with_capacity(n * 3);
        let mut ws: Vec<f32> = Vec::with_capacity(if has_w { n * 3 } else { 0 });
        pts.push(self.points[0]);
        if has_w {
            ws.push(w_at(0));
        }
        for i in 1..n - 1 {
            // A sharp direction change is a corner the hand drew on purpose
            // (zigzags, letter cusps) — keep the vertex instead of curving it.
            let d1 = self.points[i] - self.points[i - 1];
            let d2 = self.points[i + 1] - self.points[i];
            if d1.length() > f32::EPSILON
                && d2.length() > f32::EPSILON
                && d1.normalized().dot(d2.normalized()) < 0.34
            {
                // turn sharper than ~70 degrees
                pts.push(self.points[i]);
                if has_w {
                    ws.push(w_at(i));
                }
                continue;
            }
            let a = mid(self.points[i - 1], self.points[i]);
            let b = self.points[i]; // control
            let c = mid(self.points[i], self.points[i + 1]);
            let (wa, wb, wc) = (
                (w_at(i - 1) + w_at(i)) * 0.5,
                w_at(i),
                (w_at(i) + w_at(i + 1)) * 0.5,
            );
            let segs = (((b - a).length() + (c - b).length()) / 2.0).round() as usize;
            let segs = segs.clamp(1, 12);
            for s in 1..=segs {
                let t = s as f32 / segs as f32;
                let u = 1.0 - t;
                pts.push(pos2(
                    u * u * a.x + 2.0 * u * t * b.x + t * t * c.x,
                    u * u * a.y + 2.0 * u * t * b.y + t * t * c.y,
                ));
                if has_w {
                    ws.push(u * u * wa + 2.0 * u * t * wb + t * t * wc);
                }
            }
        }
        pts.push(self.points[n - 1]);
        if has_w {
            ws.push(w_at(n - 1));
        }
        InkStroke {
            points: pts,
            color: self.color,
            width: self.width,
            widths: ws,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShapeKind {
    Rect,
    Ellipse,
    Triangle,
    Diamond,
    Pentagon,
    Hexagon,
    Line,
    Arrow,
    DoubleArrow,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ShapeElem {
    pub kind: ShapeKind,
    pub start: Pos2,
    pub end: Pos2,
    pub color: Color32,
    pub width: f32,
    #[serde(default)]
    pub fill: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct StickyNote {
    /// Top-left corner in world coordinates.
    pub pos: Pos2,
    pub size: Vec2,
    pub text: String,
    pub color: Color32,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct TextElem {
    pub pos: Pos2,
    pub text: String,
    pub color: Color32,
    /// Font size in world units.
    pub size: f32,
    /// Measured size (world units), updated during painting. Not saved.
    #[serde(skip)]
    pub measured: Vec2,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ImageElem {
    /// Top-left corner in world coordinates.
    pub pos: Pos2,
    pub size: Vec2,
    /// Original encoded image bytes (png/jpeg/bmp/gif/webp).
    #[serde(with = "b64_bytes")]
    pub data: Arc<Vec<u8>>,
    /// Texture cache key, derived from `data`. Not saved.
    #[serde(skip)]
    pub id: u64,
}

#[derive(Clone, Serialize, Deserialize)]
pub enum Element {
    Ink(InkStroke),
    Shape(ShapeElem),
    Note(StickyNote),
    Text(TextElem),
    Image(ImageElem),
}

/// On-disk file format, versioned for forward compatibility.
#[derive(Serialize, Deserialize)]
pub struct BoardFile {
    pub version: u32,
    pub elements: Vec<Element>,
}

/// Base64 (de)serialization for image bytes so saved boards stay valid JSON.
pub mod b64_bytes {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use serde::{Deserialize, Deserializer, Serializer};
    use std::sync::Arc;

    pub fn serialize<S: Serializer>(data: &Arc<Vec<u8>>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(data.as_slice()))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Arc<Vec<u8>>, D::Error> {
        let s = String::deserialize(d)?;
        STANDARD
            .decode(s.as_bytes())
            .map(Arc::new)
            .map_err(serde::de::Error::custom)
    }
}

fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq <= f32::EPSILON {
        return (p - a).length();
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

/// Vertices for polygon-based shapes, computed inside the given rect.
/// Returns None for non-polygon kinds (rect, ellipse, lines).
pub fn polygon_points(kind: ShapeKind, r: Rect) -> Option<Vec<Pos2>> {
    let pts = match kind {
        ShapeKind::Triangle => vec![
            pos2(r.center().x, r.top()),
            pos2(r.right(), r.bottom()),
            pos2(r.left(), r.bottom()),
        ],
        ShapeKind::Diamond => vec![
            pos2(r.center().x, r.top()),
            pos2(r.right(), r.center().y),
            pos2(r.center().x, r.bottom()),
            pos2(r.left(), r.center().y),
        ],
        ShapeKind::Pentagon => ngon(r, 5),
        ShapeKind::Hexagon => ngon(r, 6),
        _ => return None,
    };
    Some(pts)
}

fn ngon(r: Rect, n: usize) -> Vec<Pos2> {
    let c = r.center();
    let (rx, ry) = (r.width() / 2.0, r.height() / 2.0);
    (0..n)
        .map(|i| {
            let ang = -std::f32::consts::FRAC_PI_2
                + i as f32 * std::f32::consts::TAU / n as f32;
            pos2(c.x + rx * ang.cos(), c.y + ry * ang.sin())
        })
        .collect()
}

pub fn point_in_convex(p: Pos2, pts: &[Pos2]) -> bool {
    let mut sign = 0.0f32;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        let cross = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        if cross.abs() > f32::EPSILON {
            if sign == 0.0 {
                sign = cross.signum();
            } else if sign != cross.signum() {
                return false;
            }
        }
    }
    true
}

impl Element {
    /// Bounding rectangle in world coordinates.
    pub fn bounds(&self) -> Rect {
        match self {
            Element::Ink(s) => {
                let mut r = Rect::NOTHING;
                for p in &s.points {
                    r.extend_with(*p);
                }
                r.expand(s.max_width() / 2.0)
            }
            Element::Shape(s) => Rect::from_two_pos(s.start, s.end).expand(s.width / 2.0),
            Element::Note(n) => Rect::from_min_size(n.pos, n.size),
            Element::Text(t) => {
                let size = vec2(t.measured.x.max(40.0), t.measured.y.max(t.size * 1.3));
                Rect::from_min_size(t.pos, size)
            }
            Element::Image(img) => Rect::from_min_size(img.pos, img.size),
        }
    }

    /// Hit test at a world position with the given tolerance (world units).
    pub fn hit(&self, p: Pos2, tol: f32) -> bool {
        match self {
            Element::Ink(s) => {
                let reach = s.max_width() / 2.0 + tol;
                if s.points.len() == 1 {
                    return (p - s.points[0]).length() <= reach;
                }
                s.points
                    .windows(2)
                    .any(|w| dist_to_segment(p, w[0], w[1]) <= reach)
            }
            Element::Shape(s) => {
                let reach = s.width / 2.0 + tol;
                let r = Rect::from_two_pos(s.start, s.end);
                match s.kind {
                    ShapeKind::Line | ShapeKind::Arrow | ShapeKind::DoubleArrow => {
                        dist_to_segment(p, s.start, s.end) <= reach
                    }
                    ShapeKind::Rect => {
                        if s.fill && r.contains(p) {
                            return true;
                        }
                        let outer = r.expand(reach);
                        let inner = r.shrink(reach);
                        outer.contains(p) && !(inner.is_positive() && inner.contains(p))
                    }
                    ShapeKind::Ellipse => {
                        let c = r.center();
                        let (rx, ry) = (r.width() / 2.0, r.height() / 2.0);
                        if rx <= f32::EPSILON || ry <= f32::EPSILON {
                            return dist_to_segment(p, s.start, s.end) <= reach;
                        }
                        let n = vec2((p.x - c.x) / rx, (p.y - c.y) / ry).length();
                        if s.fill && n <= 1.0 {
                            return true;
                        }
                        (n - 1.0).abs() * rx.min(ry) <= reach
                    }
                    kind => {
                        let Some(pts) = polygon_points(kind, r) else {
                            return false;
                        };
                        if s.fill && point_in_convex(p, &pts) {
                            return true;
                        }
                        (0..pts.len()).any(|i| {
                            dist_to_segment(p, pts[i], pts[(i + 1) % pts.len()]) <= reach
                        })
                    }
                }
            }
            Element::Note(_) | Element::Text(_) | Element::Image(_) => {
                self.bounds().expand(tol).contains(p)
            }
        }
    }

    /// Move the element by a world-space delta.
    pub fn translate(&mut self, delta: Vec2) {
        match self {
            Element::Ink(s) => {
                for p in &mut s.points {
                    *p += delta;
                }
            }
            Element::Shape(s) => {
                s.start += delta;
                s.end += delta;
            }
            Element::Note(n) => n.pos += delta,
            Element::Text(t) => t.pos += delta,
            Element::Image(img) => img.pos += delta,
        }
    }
}

/// Readable text color (black or white) for a given background.
pub fn contrast_color(bg: Color32) -> Color32 {
    let lum = 0.299 * bg.r() as f32 + 0.587 * bg.g() as f32 + 0.114 * bg.b() as f32;
    if lum > 140.0 {
        Color32::from_gray(25)
    } else {
        Color32::WHITE
    }
}

pub fn default_note() -> StickyNote {
    StickyNote {
        pos: pos2(0.0, 0.0),
        size: vec2(170.0, 170.0),
        text: String::new(),
        color: Color32::from_rgb(255, 242, 130), // classic yellow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A coarse 12-gon "fast circle" must come out of smoothing with gentle,
    /// continuous turns instead of 30-degree corners at each sample.
    #[test]
    fn smoothing_rounds_coarse_circle() {
        let n = 12;
        let points: Vec<Pos2> = (0..=n)
            .map(|i| {
                let a = i as f32 / n as f32 * std::f32::consts::TAU;
                pos2(100.0 * a.cos(), 100.0 * a.sin())
            })
            .collect();
        let raw = InkStroke {
            points,
            color: Color32::BLACK,
            width: 3.0,
            widths: Vec::new(),
        };
        let max_turn = |s: &InkStroke| {
            s.points
                .windows(3)
                .map(|w| {
                    let d1 = (w[1] - w[0]).normalized();
                    let d2 = (w[2] - w[1]).normalized();
                    d1.dot(d2).clamp(-1.0, 1.0).acos().to_degrees()
                })
                .fold(0.0f32, f32::max)
        };
        assert!(max_turn(&raw) > 25.0, "raw polygon should have sharp corners");

        let smooth = raw.smoothed();
        assert!(smooth.points.len() > raw.points.len() * 3);
        assert!(
            max_turn(&smooth) < 10.0,
            "smoothed turn {} deg",
            max_turn(&smooth)
        );
        // Stays on the hand's path: radius within the chord-midpoint band.
        for p in &smooth.points {
            let r = p.to_vec2().length();
            assert!((96.0..=101.0).contains(&r), "r={r}");
        }
    }

    /// Deliberate zigzag corners (near-reversals) must survive smoothing.
    #[test]
    fn smoothing_keeps_sharp_corners() {
        let points = vec![
            pos2(0.0, 0.0),
            pos2(20.0, 40.0),
            pos2(40.0, 0.0),
            pos2(60.0, 40.0),
            pos2(80.0, 0.0),
        ];
        let raw = InkStroke {
            points,
            color: Color32::BLACK,
            width: 3.0,
            widths: Vec::new(),
        };
        let smooth = raw.smoothed();
        // Each apex vertex must still be present, exactly.
        for apex in [pos2(20.0, 40.0), pos2(40.0, 0.0), pos2(60.0, 40.0)] {
            assert!(
                smooth.points.iter().any(|p| (*p - apex).length() < 0.01),
                "apex {apex:?} was rounded away"
            );
        }
    }

    fn line(n: usize) -> InkStroke {
        InkStroke {
            points: (0..n).map(|i| pos2(i as f32 * 10.0, 0.0)).collect(),
            color: Color32::BLACK,
            width: 2.0,
            widths: Vec::new(),
        }
    }

    /// Erasing the middle of a stroke must leave the two ends behind, not
    /// delete the whole thing.
    #[test]
    fn erase_splits_stroke_in_two() {
        let s = line(11); // x = 0..100
        let pieces = s.erase_along(pos2(50.0, 0.0), pos2(50.0, 0.0), 12.0);
        assert_eq!(pieces.len(), 2, "expected the stroke to be cut in two");
        assert!(pieces[0].points.iter().all(|p| p.x < 50.0));
        assert!(pieces[1].points.iter().all(|p| p.x > 50.0));
        // The erased samples are gone, everything else survives.
        let kept: usize = pieces.iter().map(|p| p.points.len()).sum();
        assert!(kept < 11 && kept >= 6, "kept {kept} of 11 samples");
    }

    /// An untouched stroke comes back whole and unchanged.
    #[test]
    fn erase_misses_leave_stroke_intact() {
        let s = line(11);
        let pieces = s.erase_along(pos2(50.0, 500.0), pos2(60.0, 500.0), 12.0);
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].points.len(), 11);
    }

    /// Sweeping the length of a stroke erases all of it.
    #[test]
    fn erase_sweep_removes_everything() {
        let s = line(11);
        let pieces = s.erase_along(pos2(0.0, 0.0), pos2(100.0, 0.0), 12.0);
        assert!(pieces.is_empty(), "expected nothing to survive");
    }

    /// A fast drag between frames must erase along the whole sweep, not just
    /// at the end point — otherwise it leaves untouched gaps behind.
    #[test]
    fn erase_follows_the_sweep_not_just_the_endpoint() {
        let s = InkStroke {
            points: (0..11).map(|i| pos2(50.0, i as f32 * 10.0)).collect(),
            color: Color32::BLACK,
            width: 2.0,
            widths: Vec::new(),
        };
        // Eraser swept across the middle of the vertical stroke.
        let pieces = s.erase_along(pos2(0.0, 50.0), pos2(100.0, 50.0), 8.0);
        assert_eq!(pieces.len(), 2, "sweep should cut the stroke");
    }
}
