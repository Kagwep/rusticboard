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
