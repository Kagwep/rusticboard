//! Board export: SVG (vector master), PNG, PDF, standalone HTML, and a
//! full ZIP bundle containing every format plus the raw JSON.

use std::fmt::Write as _;
use std::io::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use egui::{Color32, Pos2, Rect, vec2};

use crate::model::*;

const NOTE_FONT: f32 = 16.0;
const NOTE_PAD: f32 = 8.0;

pub fn content_bounds(elements: &[Element]) -> Option<Rect> {
    if elements.is_empty() {
        return None;
    }
    let mut b = Rect::NOTHING;
    for e in elements {
        b = b.union(e.bounds());
    }
    Some(b.expand(40.0))
}

fn css(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

fn alpha(c: Color32) -> f32 {
    c.a() as f32 / 255.0
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Greedy word wrap by estimated character width.
fn wrap_lines(text: &str, max_chars: usize) -> Vec<String> {
    let max_chars = max_chars.max(4);
    let mut lines = Vec::new();
    for para in text.lines() {
        if para.chars().count() <= max_chars {
            lines.push(para.to_owned());
            continue;
        }
        let mut line = String::new();
        for word in para.split_whitespace() {
            let candidate_len = line.chars().count() + word.chars().count() + 1;
            if !line.is_empty() && candidate_len > max_chars {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        if !line.is_empty() {
            lines.push(line);
        }
    }
    lines
}

fn write_text_lines(
    out: &mut String,
    x: f32,
    top: f32,
    font: f32,
    color: Color32,
    lines: &[String],
) {
    let line_h = font * 1.3;
    let mut y = top + font; // baseline of first line
    for line in lines {
        if !line.is_empty() {
            let _ = write!(
                out,
                r#"<text x="{x:.1}" y="{y:.1}" font-size="{font:.1}" fill="{}" fill-opacity="{:.3}" font-family="sans-serif">{}</text>"#,
                css(color),
                alpha(color),
                esc(line)
            );
        }
        y += line_h;
    }
}

fn arrow_head(out: &mut String, a: Pos2, b: Pos2, color: Color32, width: f32) {
    let v = b - a;
    if v.length() <= 1.0 {
        return;
    }
    let dir = v.normalized();
    let head = 12.0 + width * 2.0;
    let rot = |v: egui::Vec2, ang: f32| {
        let (s, c) = ang.sin_cos();
        vec2(c * v.x - s * v.y, s * v.x + c * v.y)
    };
    for ang in [0.5f32, -0.5] {
        let p = b - rot(dir, ang) * head;
        let _ = write!(
            out,
            r#"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="{}" stroke-width="{width:.1}" stroke-linecap="round"/>"#,
            b.x, b.y, p.x, p.y,
            css(color)
        );
    }
}

/// Sniff the mime type; transcode anything resvg can't rasterize to PNG.
fn image_payload(data: &[u8]) -> (String, Vec<u8>) {
    let mime = match data {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xFF, 0xD8, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        _ => "",
    };
    if !mime.is_empty() {
        return (mime.to_owned(), data.to_vec());
    }
    // webp/bmp etc: re-encode as png so both browsers and resvg handle it
    if let Ok(img) = image::load_from_memory(data) {
        let mut png = Vec::new();
        if img
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .is_ok()
        {
            return ("image/png".to_owned(), png);
        }
    }
    ("image/png".to_owned(), data.to_vec())
}

/// Render the whole board as a standalone SVG document.
pub fn to_svg(elements: &[Element]) -> Option<String> {
    let b = content_bounds(elements)?;
    let mut s = String::with_capacity(16 * 1024);
    let _ = write!(
        s,
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{w:.0}" height="{h:.0}" viewBox="{x:.1} {y:.1} {w:.1} {h:.1}">"#,
        x = b.min.x,
        y = b.min.y,
        w = b.width(),
        h = b.height()
    );
    let _ = write!(
        s,
        r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="#ffffff"/>"##,
        b.min.x, b.min.y, b.width(), b.height()
    );

    for e in elements {
        match e {
            Element::Ink(ink) => {
                if ink.points.len() == 1 {
                    let p = ink.points[0];
                    let _ = write!(
                        s,
                        r#"<circle cx="{:.1}" cy="{:.1}" r="{:.1}" fill="{}" fill-opacity="{:.3}"/>"#,
                        p.x, p.y,
                        (ink.max_width() / 2.0).max(0.5),
                        css(ink.color),
                        alpha(ink.color)
                    );
                } else if ink.widths.len() == ink.points.len() {
                    // Velocity-sensitive ink: one round-capped segment per pair,
                    // each at its own width.
                    for (pw, seg) in ink.widths.windows(2).zip(ink.points.windows(2)) {
                        let _ = write!(
                            s,
                            r#"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="{}" stroke-opacity="{:.3}" stroke-width="{:.1}" stroke-linecap="round"/>"#,
                            seg[0].x, seg[0].y, seg[1].x, seg[1].y,
                            css(ink.color),
                            alpha(ink.color),
                            (pw[0] + pw[1]) * 0.5
                        );
                    }
                } else {
                    let pts: String = ink
                        .points
                        .iter()
                        .map(|p| format!("{:.1},{:.1} ", p.x, p.y))
                        .collect();
                    let _ = write!(
                        s,
                        r#"<polyline points="{}" fill="none" stroke="{}" stroke-opacity="{:.3}" stroke-width="{:.1}" stroke-linecap="round" stroke-linejoin="round"/>"#,
                        pts.trim_end(),
                        css(ink.color),
                        alpha(ink.color),
                        ink.width
                    );
                }
            }
            Element::Shape(sh) => {
                let r = Rect::from_two_pos(sh.start, sh.end);
                let stroke_attrs = format!(
                    r#"stroke="{}" stroke-opacity="{:.3}" stroke-width="{:.1}" stroke-linejoin="round" stroke-linecap="round""#,
                    css(sh.color),
                    alpha(sh.color),
                    sh.width
                );
                let fill_attrs = if sh.fill {
                    format!(r#"fill="{}" fill-opacity="0.2""#, css(sh.color))
                } else {
                    r#"fill="none""#.to_owned()
                };
                match sh.kind {
                    ShapeKind::Rect => {
                        let _ = write!(
                            s,
                            r#"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="2" {fill_attrs} {stroke_attrs}/>"#,
                            r.min.x, r.min.y, r.width(), r.height()
                        );
                    }
                    ShapeKind::Ellipse => {
                        let c = r.center();
                        let _ = write!(
                            s,
                            r#"<ellipse cx="{:.1}" cy="{:.1}" rx="{:.1}" ry="{:.1}" {fill_attrs} {stroke_attrs}/>"#,
                            c.x, c.y,
                            r.width() / 2.0,
                            r.height() / 2.0
                        );
                    }
                    ShapeKind::Line => {
                        let _ = write!(
                            s,
                            r#"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" {stroke_attrs}/>"#,
                            sh.start.x, sh.start.y, sh.end.x, sh.end.y
                        );
                    }
                    ShapeKind::Arrow | ShapeKind::DoubleArrow => {
                        let _ = write!(
                            s,
                            r#"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" {stroke_attrs}/>"#,
                            sh.start.x, sh.start.y, sh.end.x, sh.end.y
                        );
                        arrow_head(&mut s, sh.start, sh.end, sh.color, sh.width);
                        if sh.kind == ShapeKind::DoubleArrow {
                            arrow_head(&mut s, sh.end, sh.start, sh.color, sh.width);
                        }
                    }
                    kind => {
                        if let Some(pts) = polygon_points(kind, r) {
                            let pts_s: String = pts
                                .iter()
                                .map(|p| format!("{:.1},{:.1} ", p.x, p.y))
                                .collect();
                            let _ = write!(
                                s,
                                r#"<polygon points="{}" {fill_attrs} {stroke_attrs}/>"#,
                                pts_s.trim_end()
                            );
                        }
                    }
                }
            }
            Element::Note(n) => {
                let _ = write!(
                    s,
                    r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="4" fill="#000000" fill-opacity="0.10"/>"##,
                    n.pos.x + 2.0,
                    n.pos.y + 3.0,
                    n.size.x,
                    n.size.y
                );
                let _ = write!(
                    s,
                    r#"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" rx="4" fill="{}"/>"#,
                    n.pos.x, n.pos.y, n.size.x, n.size.y,
                    css(n.color)
                );
                if !n.text.is_empty() {
                    let max_chars =
                        ((n.size.x - 2.0 * NOTE_PAD) / (NOTE_FONT * 0.52)) as usize;
                    let lines = wrap_lines(&n.text, max_chars);
                    write_text_lines(
                        &mut s,
                        n.pos.x + NOTE_PAD,
                        n.pos.y + NOTE_PAD,
                        NOTE_FONT,
                        contrast_color(n.color),
                        &lines,
                    );
                }
            }
            Element::Text(t) => {
                if !t.text.is_empty() {
                    let lines: Vec<String> = t.text.lines().map(str::to_owned).collect();
                    write_text_lines(&mut s, t.pos.x, t.pos.y, t.size, t.color, &lines);
                }
            }
            Element::Image(img) => {
                let (mime, bytes) = image_payload(&img.data);
                let _ = write!(
                    s,
                    r#"<image x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" preserveAspectRatio="none" xlink:href="data:{mime};base64,{}"/>"#,
                    img.pos.x, img.pos.y, img.size.x, img.size.y,
                    B64.encode(&bytes)
                );
            }
        }
    }
    s.push_str("</svg>");
    Some(s)
}

pub fn svg_to_png(svg: &str) -> Result<Vec<u8>, String> {
    let mut opt = resvg::usvg::Options::default();
    opt.fontdb_mut().load_system_fonts();
    let tree = resvg::usvg::Tree::from_str(svg, &opt).map_err(|e| e.to_string())?;
    let size = tree.size();
    let scale = 2.0f32.min(4000.0 / size.width().max(size.height())).max(0.1);
    let w = ((size.width() * scale).ceil() as u32).max(1);
    let h = ((size.height() * scale).ceil() as u32).max(1);
    let mut pixmap =
        resvg::tiny_skia::Pixmap::new(w, h).ok_or_else(|| "pixmap allocation failed".to_owned())?;
    pixmap.fill(resvg::tiny_skia::Color::WHITE);
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().map_err(|e| e.to_string())
}

pub fn svg_to_pdf(svg: &str) -> Result<Vec<u8>, String> {
    let mut opt = svg2pdf::usvg::Options::default();
    opt.fontdb_mut().load_system_fonts();
    let tree = svg2pdf::usvg::Tree::from_str(svg, &opt).map_err(|e| e.to_string())?;
    svg2pdf::to_pdf(
        &tree,
        svg2pdf::ConversionOptions::default(),
        svg2pdf::PageOptions::default(),
    )
    .map_err(|e| e.to_string())
}

pub fn to_html(svg: &str, json: &str, title: &str) -> String {
    // Keep the embedded JSON from terminating the script block early.
    let safe_json = json.replace("</", "<\\/");
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>
  body {{ margin: 0; background: #f3f3f3; font-family: system-ui, sans-serif; }}
  header {{ padding: 12px 20px; background: #fff; border-bottom: 1px solid #ddd; }}
  header h1 {{ font-size: 16px; margin: 0; font-weight: 600; }}
  main {{ display: flex; justify-content: center; padding: 24px; }}
  .board {{ background: #fff; box-shadow: 0 2px 12px rgba(0,0,0,.12); border-radius: 8px; overflow: auto; max-width: 95vw; }}
  .board svg {{ display: block; max-width: 100%; height: auto; }}
  footer {{ text-align: center; color: #999; font-size: 12px; padding-bottom: 16px; }}
</style>
</head>
<body>
<header><h1>{title}</h1></header>
<main><div class="board">{svg}</div></main>
<footer>Exported from Rustic Whiteboard &middot; board data embedded below</footer>
<script id="board-data" type="application/json">{safe_json}</script>
</body>
</html>
"#
    )
}

/// Full export: zip with png + svg + pdf + html + json.
pub fn full_zip(svg: &str, json: &str, title: &str) -> Result<Vec<u8>, String> {
    let png = svg_to_png(svg)?;
    let pdf = svg_to_pdf(svg)?;
    let html = to_html(svg, json, title);

    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut cursor);
        let opts = zip::write::SimpleFileOptions::default();
        let files: [(&str, &[u8]); 5] = [
            ("board.png", &png),
            ("board.svg", svg.as_bytes()),
            ("board.pdf", &pdf),
            ("board.html", html.as_bytes()),
            ("board.json", json.as_bytes()),
        ];
        for (name, data) in files {
            z.start_file(name, opts).map_err(|e| e.to_string())?;
            z.write_all(data).map_err(|e| e.to_string())?;
        }
        z.finish().map_err(|e| e.to_string())?;
    }
    Ok(cursor.into_inner())
}
