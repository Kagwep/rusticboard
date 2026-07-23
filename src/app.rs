use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use egui::{
    Align, Align2, Button, Color32, FontId, Key, KeyboardShortcut, Layout, Margin, Modifiers,
    PointerButton, Pos2, Rect, RichText, Rounding, Sense, Slider, Stroke, TextEdit,
    TextureHandle, Vec2, Visuals, pos2, vec2,
};
use serde::{Deserialize, Serialize};

use crate::export;
use crate::model::*;

const MAX_UNDO: usize = 100;
const ACCENT: Color32 = Color32::from_rgb(0, 120, 215);
const ACCENT_BG: Color32 = Color32::from_rgb(219, 234, 254);

const PEN_COLORS: [Color32; 8] = [
    Color32::from_rgb(26, 26, 26),
    Color32::from_rgb(128, 128, 128),
    Color32::from_rgb(232, 17, 35),
    Color32::from_rgb(247, 99, 12),
    Color32::from_rgb(255, 185, 0),
    Color32::from_rgb(16, 124, 16),
    Color32::from_rgb(0, 120, 215),
    Color32::from_rgb(136, 108, 228),
];

const HL_COLORS: [Color32; 5] = [
    Color32::from_rgb(255, 230, 0),
    Color32::from_rgb(128, 255, 64),
    Color32::from_rgb(64, 224, 255),
    Color32::from_rgb(255, 64, 192),
    Color32::from_rgb(255, 160, 0),
];

const NOTE_COLORS: [Color32; 6] = [
    Color32::from_rgb(255, 242, 130),
    Color32::from_rgb(202, 245, 160),
    Color32::from_rgb(255, 200, 221),
    Color32::from_rgb(192, 240, 240),
    Color32::from_rgb(255, 214, 165),
    Color32::from_rgb(228, 193, 249),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Select,
    Pen,
    Highlighter,
    Eraser,
    Shape,
    Note,
    Text,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dock {
    Bottom,
    Top,
    Left,
    Right,
}

#[derive(Clone, Copy)]
enum ExportKind {
    Png,
    Svg,
    Pdf,
    Html,
    Zip,
}

/// Small user preferences persisted between sessions.
#[derive(Clone, Serialize, Deserialize)]
struct Settings {
    dock: Dock,
    pen_color: Color32,
    pen_width: f32,
    hl_color: Color32,
    hl_width: f32,
    note_color: Color32,
    text_size: f32,
    shape_fill: bool,
}

/// Screen <-> world transform for the current frame.
#[derive(Clone, Copy)]
struct Camera {
    origin: Pos2,
    pan: Vec2,
    zoom: f32,
}

impl Camera {
    fn to_screen(&self, world: Pos2) -> Pos2 {
        self.origin + (world.to_vec2() - self.pan) * self.zoom
    }
    fn to_world(&self, screen: Pos2) -> Pos2 {
        ((screen - self.origin) / self.zoom + self.pan).to_pos2()
    }
}

pub struct WhiteboardApp {
    elements: Vec<Element>,
    undo_stack: Vec<Vec<Element>>,
    redo_stack: Vec<Vec<Element>>,

    tool: Tool,
    shape_kind: ShapeKind,
    shape_fill: bool,
    pen_color: Color32,
    pen_width: f32,
    hl_color: Color32,
    hl_width: f32,
    note_color: Color32,
    text_size: f32,
    dock: Dock,

    pan: Vec2,
    zoom: f32,

    // Transient interaction state
    current_stroke: Option<InkStroke>,
    /// Smoothed velocity→width factor for the in-progress pen stroke.
    ink_ema: f32,
    shape_start: Option<Pos2>,
    selected: Option<usize>,
    editing: Option<usize>,
    pending_focus: bool,
    erase_active: bool,
    moving: bool,
    panning: bool,
    resizing: bool,
    last_canvas: Rect,
    textures: HashMap<u64, Option<TextureHandle>>,

    file: Option<PathBuf>,
    dirty: bool,
    status_msg: Option<String>,
}

impl WhiteboardApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = &cc.egui_ctx;
        ctx.set_visuals(Visuals::light());
        let mut style = (*ctx.style()).clone();
        style.spacing.button_padding = vec2(10.0, 6.0);
        style.spacing.item_spacing = vec2(7.0, 6.0);
        for w in [
            &mut style.visuals.widgets.noninteractive,
            &mut style.visuals.widgets.inactive,
            &mut style.visuals.widgets.hovered,
            &mut style.visuals.widgets.active,
            &mut style.visuals.widgets.open,
        ] {
            w.rounding = Rounding::same(8.0);
        }
        style.visuals.window_rounding = Rounding::same(12.0);
        ctx.set_style(style);

        let mut app = Self {
            elements: Vec::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            tool: Tool::Pen,
            shape_kind: ShapeKind::Rect,
            shape_fill: false,
            pen_color: PEN_COLORS[0],
            pen_width: 3.0,
            hl_color: HL_COLORS[0],
            hl_width: 14.0,
            note_color: NOTE_COLORS[0],
            text_size: 24.0,
            dock: Dock::Bottom,
            pan: Vec2::ZERO,
            zoom: 1.0,
            current_stroke: None,
            ink_ema: 1.0,
            shape_start: None,
            selected: None,
            editing: None,
            pending_focus: false,
            erase_active: false,
            moving: false,
            panning: false,
            resizing: false,
            last_canvas: Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0)),
            textures: HashMap::new(),
            file: None,
            dirty: false,
            status_msg: None,
        };
        if let Some(storage) = cc.storage {
            if let Some(s) = eframe::get_value::<Settings>(storage, "settings") {
                app.dock = s.dock;
                app.pen_color = s.pen_color;
                app.pen_width = s.pen_width;
                app.hl_color = s.hl_color;
                app.hl_width = s.hl_width;
                app.note_color = s.note_color;
                app.text_size = s.text_size;
                app.shape_fill = s.shape_fill;
            }
        }
        // Opened via file association / double-clicked .wboard file?
        if let Some(arg) = std::env::args().nth(1) {
            let path = PathBuf::from(arg);
            if path.is_file() {
                app.open_path(path);
            }
        }
        app
    }

    fn settings(&self) -> Settings {
        Settings {
            dock: self.dock,
            pen_color: self.pen_color,
            pen_width: self.pen_width,
            hl_color: self.hl_color,
            hl_width: self.hl_width,
            note_color: self.note_color,
            text_size: self.text_size,
            shape_fill: self.shape_fill,
        }
    }

    fn camera(&self, rect: Rect) -> Camera {
        Camera {
            origin: rect.min,
            pan: self.pan,
            zoom: self.zoom,
        }
    }

    fn board_title(&self) -> String {
        self.file
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Rustic Whiteboard".to_owned())
    }

    // ---------- history ----------

    fn snapshot(&mut self) {
        self.undo_stack.push(self.elements.clone());
        if self.undo_stack.len() > MAX_UNDO {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.dirty = true;
    }

    fn undo(&mut self) {
        if let Some(prev) = self.undo_stack.pop() {
            self.redo_stack
                .push(std::mem::replace(&mut self.elements, prev));
            self.selected = None;
            self.editing = None;
            self.dirty = true;
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack
                .push(std::mem::replace(&mut self.elements, next));
            self.selected = None;
            self.editing = None;
            self.dirty = true;
        }
    }

    // ---------- file ----------

    fn save_board(&mut self, save_as: bool) {
        let path = if save_as { None } else { self.file.clone() };
        let path = path.or_else(|| {
            rfd::FileDialog::new()
                .add_filter("Whiteboard", &["wboard"])
                .add_filter("JSON", &["json"])
                .set_file_name("untitled.wboard")
                .save_file()
        });
        let Some(path) = path else { return };
        let board = BoardFile {
            version: 2,
            elements: self.elements.clone(),
        };
        match serde_json::to_vec_pretty(&board).map_err(|e| e.to_string()) {
            Ok(bytes) => match std::fs::write(&path, bytes) {
                Ok(()) => {
                    self.file = Some(path);
                    self.dirty = false;
                    self.status_msg = None;
                }
                Err(e) => self.status_msg = Some(format!("Save failed: {e}")),
            },
            Err(e) => self.status_msg = Some(format!("Save failed: {e}")),
        }
    }

    fn open(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Whiteboard", &["wboard", "json"])
            .pick_file()
        else {
            return;
        };
        self.open_path(path);
    }

    fn open_path(&mut self, path: PathBuf) {
        let result = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|s| serde_json::from_str::<BoardFile>(&s).map_err(|e| e.to_string()));
        match result {
            Ok(board) => {
                if !self.elements.is_empty() {
                    self.snapshot();
                }
                self.elements = board.elements;
                self.selected = None;
                self.editing = None;
                self.textures.clear();
                self.file = Some(path);
                self.dirty = false;
                self.status_msg = None;
                self.reset_view();
            }
            Err(e) => self.status_msg = Some(format!("Open failed: {e}")),
        }
    }

    fn new_board(&mut self) {
        if !self.elements.is_empty() {
            self.snapshot();
        }
        self.elements.clear();
        self.selected = None;
        self.editing = None;
        self.textures.clear();
        self.file = None;
        self.dirty = false;
        self.status_msg = None;
        self.pan = Vec2::ZERO;
        self.zoom = 1.0;
    }

    // ---------- export ----------

    fn export(&mut self, kind: ExportKind) {
        let Some(svg) = export::to_svg(&self.elements) else {
            self.status_msg = Some("Nothing to export — the board is empty".to_owned());
            return;
        };
        let (label, ext, default_name) = match kind {
            ExportKind::Png => ("PNG image", "png", "board.png"),
            ExportKind::Svg => ("SVG vector image", "svg", "board.svg"),
            ExportKind::Pdf => ("PDF document", "pdf", "board.pdf"),
            ExportKind::Html => ("HTML page", "html", "board.html"),
            ExportKind::Zip => ("ZIP bundle", "zip", "board-export.zip"),
        };
        let Some(path) = rfd::FileDialog::new()
            .add_filter(label, &[ext])
            .set_file_name(default_name)
            .save_file()
        else {
            return;
        };
        let json = serde_json::to_string_pretty(&BoardFile {
            version: 2,
            elements: self.elements.clone(),
        })
        .unwrap_or_default();
        let title = self.board_title();
        let result: Result<Vec<u8>, String> = match kind {
            ExportKind::Png => export::svg_to_png(&svg),
            ExportKind::Svg => Ok(svg.clone().into_bytes()),
            ExportKind::Pdf => export::svg_to_pdf(&svg),
            ExportKind::Html => Ok(export::to_html(&svg, &json, &title).into_bytes()),
            ExportKind::Zip => export::full_zip(&svg, &json, &title),
        };
        match result.and_then(|bytes| std::fs::write(&path, bytes).map_err(|e| e.to_string())) {
            Ok(()) => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.status_msg = Some(format!("Exported {name}"));
            }
            Err(e) => self.status_msg = Some(format!("Export failed: {e}")),
        }
    }

    // ---------- images & clipboard ----------

    fn add_image_bytes(&mut self, data: Vec<u8>) {
        let Ok(img) = image::load_from_memory(&data) else {
            self.status_msg = Some("Unsupported image format".to_owned());
            return;
        };
        let (w, h) = (img.width() as f32, img.height() as f32);
        let scale = (500.0 / w.max(h)).min(1.0);
        let size = vec2(w, h) * scale;
        let center = self.camera(self.last_canvas).to_world(self.last_canvas.center());
        self.snapshot();
        self.elements.push(Element::Image(ImageElem {
            pos: center - size / 2.0,
            size,
            data: Arc::new(data),
            id: 0,
        }));
        self.selected = Some(self.elements.len() - 1);
        self.editing = None;
        self.tool = Tool::Select;
        self.status_msg = None;
    }

    fn insert_image_dialog(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Images", &["png", "jpg", "jpeg", "bmp", "gif", "webp"])
            .pick_file()
        else {
            return;
        };
        match std::fs::read(&path) {
            Ok(data) => self.add_image_bytes(data),
            Err(e) => self.status_msg = Some(format!("Could not read image: {e}")),
        }
    }

    fn paste_clipboard(&mut self) {
        match arboard::Clipboard::new() {
            Ok(mut cb) => {
                if let Ok(img) = cb.get_image() {
                    let (w, h) = (img.width as u32, img.height as u32);
                    if let Some(buf) = image::RgbaImage::from_raw(w, h, img.bytes.into_owned()) {
                        let mut png = Vec::new();
                        if image::DynamicImage::ImageRgba8(buf)
                            .write_to(
                                &mut std::io::Cursor::new(&mut png),
                                image::ImageFormat::Png,
                            )
                            .is_ok()
                        {
                            self.add_image_bytes(png);
                            return;
                        }
                    }
                    self.status_msg = Some("Could not read clipboard image".to_owned());
                } else if let Ok(text) = cb.get_text() {
                    if !text.trim().is_empty() {
                        self.snapshot();
                        let center = self
                            .camera(self.last_canvas)
                            .to_world(self.last_canvas.center());
                        self.elements.push(Element::Text(TextElem {
                            pos: center,
                            text,
                            color: self.pen_color,
                            size: self.text_size,
                            measured: Vec2::ZERO,
                        }));
                        self.selected = Some(self.elements.len() - 1);
                        self.tool = Tool::Select;
                    }
                }
            }
            Err(e) => self.status_msg = Some(format!("Clipboard error: {e}")),
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        for path in dropped {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            match ext.as_str() {
                "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp" => match std::fs::read(&path) {
                    Ok(data) => self.add_image_bytes(data),
                    Err(e) => self.status_msg = Some(format!("Could not read image: {e}")),
                },
                "wboard" | "json" => self.open_path(path),
                _ => {
                    self.status_msg =
                        Some(format!("Unsupported file: {}", path.display()));
                }
            }
        }
    }

    // ---------- view ----------

    fn zoom_step(&mut self, factor: f32) {
        let rect = self.last_canvas;
        let center = rect.center();
        let cam = self.camera(rect);
        let world = cam.to_world(center);
        self.zoom = (self.zoom * factor).clamp(0.05, 10.0);
        self.pan = world.to_vec2() - (center - rect.min) / self.zoom;
    }

    fn reset_view(&mut self) {
        let rect = self.last_canvas;
        if self.elements.is_empty() {
            self.pan = Vec2::ZERO;
            self.zoom = 1.0;
            return;
        }
        let mut b = Rect::NOTHING;
        for e in &self.elements {
            b = b.union(e.bounds());
        }
        let margin = 80.0;
        let zx = (rect.width() - margin) / b.width().max(1.0);
        let zy = (rect.height() - margin) / b.height().max(1.0);
        self.zoom = zx.min(zy).clamp(0.05, 1.5);
        self.pan = b.center().to_vec2() - (rect.center() - rect.min) / self.zoom;
    }

    // ---------- selection helpers ----------

    fn hit_topmost(&self, p: Pos2, tol: f32) -> Option<usize> {
        (0..self.elements.len())
            .rev()
            .find(|&i| self.elements[i].hit(p, tol))
    }

    fn stop_editing(&mut self) {
        if let Some(idx) = self.editing {
            if let Some(Element::Text(t)) = self.elements.get(idx) {
                if t.text.trim().is_empty() {
                    self.elements.remove(idx);
                    self.selected = None;
                }
            }
        }
        self.editing = None;
    }

    fn delete_selected(&mut self) {
        if let Some(idx) = self.selected {
            if idx < self.elements.len() {
                self.snapshot();
                self.elements.remove(idx);
            }
            self.selected = None;
            self.editing = None;
        }
    }

    fn handle_rect(&self, cam: &Camera) -> Option<Rect> {
        let idx = self.selected?;
        let e = self.elements.get(idx)?;
        if matches!(e, Element::Note(_) | Element::Image(_)) {
            let corner = cam.to_screen(e.bounds().max);
            Some(Rect::from_center_size(corner, vec2(10.0, 10.0)))
        } else {
            None
        }
    }

    fn resize_selected(&mut self, delta: Vec2) {
        let Some(idx) = self.selected else { return };
        match self.elements.get_mut(idx) {
            Some(Element::Note(n)) => {
                n.size = (n.size + delta).max(vec2(70.0, 60.0));
            }
            Some(Element::Image(img)) => {
                let aspect = img.size.x / img.size.y.max(0.001);
                let nx = (img.size.x + delta.x).max(30.0);
                img.size = vec2(nx, nx / aspect);
            }
            _ => {}
        }
    }

    // ---------- shortcuts ----------

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let any_focus = ctx.memory(|m| m.focused().is_some());

        let (save, save_as) = ctx.input_mut(|i| {
            (
                i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::S)),
                i.consume_shortcut(&KeyboardShortcut::new(
                    Modifiers::COMMAND | Modifiers::SHIFT,
                    Key::S,
                )),
            )
        });
        if save_as {
            self.save_board(true);
        } else if save {
            self.save_board(false);
        }

        if !any_focus {
            let (undo, redo, open, newb, paste) = ctx.input_mut(|i| {
                (
                    i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::Z)),
                    i.consume_shortcut(&KeyboardShortcut::new(
                        Modifiers::COMMAND | Modifiers::SHIFT,
                        Key::Z,
                    )) || i
                        .consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::Y)),
                    i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::O)),
                    i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::N)),
                    i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::V)),
                )
            });
            if undo {
                self.undo();
            }
            if redo {
                self.redo();
            }
            if open {
                self.open();
            }
            if newb {
                self.new_board();
            }
            if paste {
                self.paste_clipboard();
            }

            ctx.input(|i| {
                if i.modifiers.is_none() {
                    if i.key_pressed(Key::V) {
                        self.tool = Tool::Select;
                    }
                    if i.key_pressed(Key::P) {
                        self.tool = Tool::Pen;
                    }
                    if i.key_pressed(Key::H) {
                        self.tool = Tool::Highlighter;
                    }
                    if i.key_pressed(Key::E) {
                        self.tool = Tool::Eraser;
                    }
                    if i.key_pressed(Key::S) {
                        self.tool = Tool::Shape;
                    }
                    if i.key_pressed(Key::N) {
                        self.tool = Tool::Note;
                    }
                    if i.key_pressed(Key::T) {
                        self.tool = Tool::Text;
                    }
                }
            });

            if ctx.input(|i| i.key_pressed(Key::Delete)) && self.editing.is_none() {
                self.delete_selected();
            }
        }

        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.editing.is_some() {
                self.stop_editing();
            } else {
                self.selected = None;
            }
        }
    }

    // ---------- menu bar ----------

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        egui::menu::bar(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("New            Ctrl+N").clicked() {
                    self.new_board();
                    ui.close_menu();
                }
                if ui.button("Open…          Ctrl+O").clicked() {
                    self.open();
                    ui.close_menu();
                }
                if ui.button("Save           Ctrl+S").clicked() {
                    self.save_board(false);
                    ui.close_menu();
                }
                if ui.button("Save As…       Ctrl+Shift+S").clicked() {
                    self.save_board(true);
                    ui.close_menu();
                }
                ui.separator();
                ui.menu_button("Export", |ui| {
                    if ui.button("PNG image…").clicked() {
                        self.export(ExportKind::Png);
                        ui.close_menu();
                    }
                    if ui.button("SVG vector…").clicked() {
                        self.export(ExportKind::Svg);
                        ui.close_menu();
                    }
                    if ui.button("PDF document…").clicked() {
                        self.export(ExportKind::Pdf);
                        ui.close_menu();
                    }
                    if ui.button("HTML page…").clicked() {
                        self.export(ExportKind::Html);
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Full export (ZIP: png+svg+pdf+html+json)…").clicked() {
                        self.export(ExportKind::Zip);
                        ui.close_menu();
                    }
                });
                ui.separator();
                if ui.button("Exit").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
            ui.menu_button("Edit", |ui| {
                if ui
                    .add_enabled(!self.undo_stack.is_empty(), Button::new("Undo    Ctrl+Z"))
                    .clicked()
                {
                    self.undo();
                    ui.close_menu();
                }
                if ui
                    .add_enabled(!self.redo_stack.is_empty(), Button::new("Redo    Ctrl+Y"))
                    .clicked()
                {
                    self.redo();
                    ui.close_menu();
                }
                ui.separator();
                if ui.button("Paste image/text    Ctrl+V").clicked() {
                    self.paste_clipboard();
                    ui.close_menu();
                }
                ui.separator();
                if ui
                    .add_enabled(self.selected.is_some(), Button::new("Delete    Del"))
                    .clicked()
                {
                    self.delete_selected();
                    ui.close_menu();
                }
                if ui
                    .add_enabled(!self.elements.is_empty(), Button::new("Clear board"))
                    .clicked()
                {
                    self.snapshot();
                    self.elements.clear();
                    self.selected = None;
                    self.editing = None;
                    ui.close_menu();
                }
            });
            ui.menu_button("Insert", |ui| {
                if ui.button("Image…   (or Ctrl+V / drag & drop)").clicked() {
                    self.insert_image_dialog();
                    ui.close_menu();
                }
                if ui.button("Sticky note   N").clicked() {
                    self.tool = Tool::Note;
                    ui.close_menu();
                }
                if ui.button("Text   T").clicked() {
                    self.tool = Tool::Text;
                    ui.close_menu();
                }
            });
            ui.menu_button("View", |ui| {
                if ui.button("Zoom in").clicked() {
                    self.zoom_step(1.25);
                    ui.close_menu();
                }
                if ui.button("Zoom out").clicked() {
                    self.zoom_step(0.8);
                    ui.close_menu();
                }
                if ui.button("Zoom 100%").clicked() {
                    let f = 1.0 / self.zoom;
                    self.zoom_step(f);
                    ui.close_menu();
                }
                if ui.button("Fit content").clicked() {
                    self.reset_view();
                    ui.close_menu();
                }
                ui.separator();
                ui.menu_button("Toolbar position", |ui| {
                    for (d, label) in [
                        (Dock::Bottom, "Bottom"),
                        (Dock::Top, "Top"),
                        (Dock::Left, "Left"),
                        (Dock::Right, "Right"),
                    ] {
                        if ui.selectable_label(self.dock == d, label).clicked() {
                            self.dock = d;
                            ui.ctx().request_repaint();
                            ui.close_menu();
                        }
                    }
                });
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let name = format!(
                    "{}{}",
                    self.board_title(),
                    if self.dirty { " *" } else { "" }
                );
                ui.weak(name);
                if let Some(msg) = self.status_msg.clone() {
                    let color = if msg.contains("failed") || msg.contains("error") {
                        Color32::from_rgb(200, 40, 40)
                    } else {
                        Color32::from_gray(110)
                    };
                    ui.separator();
                    ui.colored_label(color, msg);
                }
            });
        });
    }

    // ---------- floating islands ----------

    fn island_frame(style: &egui::Style) -> egui::Frame {
        egui::Frame::popup(style)
            .rounding(Rounding::same(14.0))
            .inner_margin(Margin::symmetric(10.0, 8.0))
    }

    fn tool_island(&mut self, ctx: &egui::Context) {
        let (anchor, offset) = match self.dock {
            Dock::Bottom => (Align2::CENTER_BOTTOM, vec2(0.0, -14.0)),
            Dock::Top => (Align2::CENTER_TOP, vec2(0.0, 44.0)),
            Dock::Left => (Align2::LEFT_CENTER, vec2(14.0, 0.0)),
            Dock::Right => (Align2::RIGHT_CENTER, vec2(-14.0, 0.0)),
        };
        let vertical = matches!(self.dock, Dock::Left | Dock::Right);
        // Per-dock ids: an Area is anchored using its size cached under its id,
        // so reusing one id across orientation changes positions the island
        // with stale dimensions (often off-screen).
        egui::Area::new(egui::Id::new(("tool_island", dock_key(self.dock))))
            .anchor(anchor, offset)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Self::island_frame(ui.style()).show(ui, |ui| {
                    if vertical {
                        ui.vertical(|ui| self.tool_buttons(ui));
                    } else {
                        ui.horizontal(|ui| self.tool_buttons(ui));
                    }
                });
            });
    }

    fn tool_buttons(&mut self, ui: &mut egui::Ui) {
        if tool_button(ui, false, "Move toolbar (Bottom → Top → Left → Right)", icon_grip)
            .clicked()
        {
            self.dock = match self.dock {
                Dock::Bottom => Dock::Top,
                Dock::Top => Dock::Left,
                Dock::Left => Dock::Right,
                Dock::Right => Dock::Bottom,
            };
            // Let the freshly-keyed islands complete their sizing pass right away.
            ui.ctx().request_repaint();
        }
        ui.separator();
        let (pen, hl, note) = (self.pen_color, self.hl_color, self.note_color);
        if tool_button(ui, self.tool == Tool::Select, "Select (V)", icon_select).clicked() {
            self.tool = Tool::Select;
            self.editing = None;
        }
        if tool_button(ui, self.tool == Tool::Pen, "Pen (P)", move |p, r, c| {
            icon_pen(p, r, c, pen);
        })
        .clicked()
        {
            self.tool = Tool::Pen;
            self.editing = None;
        }
        if tool_button(ui, self.tool == Tool::Highlighter, "Highlighter (H)", move |p, r, c| {
            icon_highlighter(p, r, c, hl);
        })
        .clicked()
        {
            self.tool = Tool::Highlighter;
            self.editing = None;
        }
        if tool_button(ui, self.tool == Tool::Eraser, "Eraser (E)", icon_eraser).clicked() {
            self.tool = Tool::Eraser;
            self.editing = None;
        }
        if tool_button(ui, self.tool == Tool::Shape, "Shapes (S)", icon_shapes).clicked() {
            self.tool = Tool::Shape;
            self.editing = None;
        }
        if tool_button(ui, self.tool == Tool::Note, "Sticky note (N)", move |p, r, _c| {
            icon_note(p, r, note);
        })
        .clicked()
        {
            self.tool = Tool::Note;
            self.editing = None;
        }
        if tool_button(ui, self.tool == Tool::Text, "Text (T)", icon_text).clicked() {
            self.tool = Tool::Text;
            self.editing = None;
        }
        ui.separator();
        if tool_button(ui, false, "Insert image (Ctrl+V pastes, drag & drop works too)", icon_image)
            .clicked()
        {
            self.insert_image_dialog();
        }
    }

    fn options_island(&mut self, ctx: &egui::Context) {
        if !matches!(
            self.tool,
            Tool::Pen | Tool::Highlighter | Tool::Shape | Tool::Note | Tool::Text
        ) {
            return;
        }
        // Beside the tool island: above/below when docked top/bottom,
        // a compact vertical panel next to it when docked left/right.
        let (anchor, offset) = match self.dock {
            Dock::Bottom => (Align2::CENTER_BOTTOM, vec2(0.0, -76.0)),
            Dock::Top => (Align2::CENTER_TOP, vec2(0.0, 106.0)),
            Dock::Left => (Align2::LEFT_CENTER, vec2(82.0, 0.0)),
            Dock::Right => (Align2::RIGHT_CENTER, vec2(-82.0, 0.0)),
        };
        let vertical = matches!(self.dock, Dock::Left | Dock::Right);
        egui::Area::new(egui::Id::new(("options_island", dock_key(self.dock))))
            .anchor(anchor, offset)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Self::island_frame(ui.style()).show(ui, |ui| {
                    if vertical {
                        ui.set_max_width(150.0);
                        ui.vertical(|ui| self.options_contents(ui, true));
                    } else {
                        ui.horizontal(|ui| self.options_contents(ui, false));
                    }
                });
            });
    }

    fn options_contents(&mut self, ui: &mut egui::Ui, vertical: bool) {
        ui.style_mut().spacing.slider_width = 90.0;
        match self.tool {
            Tool::Pen => {
                wrap_group(ui, vertical, |ui| {
                    swatches(ui, &PEN_COLORS, &mut self.pen_color);
                });
                ui.separator();
                ui.add(Slider::new(&mut self.pen_width, 1.0..=16.0).text("px"));
            }
            Tool::Highlighter => {
                wrap_group(ui, vertical, |ui| {
                    swatches(ui, &HL_COLORS, &mut self.hl_color);
                });
                ui.separator();
                ui.add(Slider::new(&mut self.hl_width, 6.0..=30.0).text("px"));
            }
            Tool::Shape => {
                let kinds: [(ShapeKind, &str); 9] = [
                    (ShapeKind::Rect, "Rectangle"),
                    (ShapeKind::Ellipse, "Ellipse"),
                    (ShapeKind::Triangle, "Triangle"),
                    (ShapeKind::Diamond, "Diamond"),
                    (ShapeKind::Pentagon, "Pentagon"),
                    (ShapeKind::Hexagon, "Hexagon"),
                    (ShapeKind::Line, "Line"),
                    (ShapeKind::Arrow, "Arrow"),
                    (ShapeKind::DoubleArrow, "Double arrow"),
                ];
                wrap_group(ui, vertical, |ui| {
                    for (k, tip) in kinds {
                        if shape_kind_button(ui, k, self.shape_kind == k, tip) {
                            self.shape_kind = k;
                        }
                    }
                });
                ui.separator();
                if ui
                    .selectable_label(self.shape_fill, "Fill")
                    .on_hover_text("Fill shapes with a translucent tint")
                    .clicked()
                {
                    self.shape_fill = !self.shape_fill;
                }
                ui.separator();
                wrap_group(ui, vertical, |ui| {
                    swatches(ui, &PEN_COLORS, &mut self.pen_color);
                });
                ui.separator();
                ui.add(Slider::new(&mut self.pen_width, 1.0..=16.0).text("px"));
            }
            Tool::Note => {
                wrap_group(ui, vertical, |ui| {
                    swatches(ui, &NOTE_COLORS, &mut self.note_color);
                });
            }
            Tool::Text => {
                wrap_group(ui, vertical, |ui| {
                    swatches(ui, &PEN_COLORS, &mut self.pen_color);
                });
                ui.separator();
                ui.add(Slider::new(&mut self.text_size, 12.0..=72.0).text("size"));
            }
            _ => {}
        }
    }

    fn zoom_island(&mut self, ctx: &egui::Context) {
        egui::Area::new(egui::Id::new("zoom_island"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-14.0, -14.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Self::island_frame(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("−").on_hover_text("Zoom out").clicked() {
                            self.zoom_step(0.8);
                        }
                        if ui
                            .button(format!("{:.0}%", self.zoom * 100.0))
                            .on_hover_text("Reset to 100%")
                            .clicked()
                        {
                            let f = 1.0 / self.zoom;
                            self.zoom_step(f);
                        }
                        if ui.button("+").on_hover_text("Zoom in").clicked() {
                            self.zoom_step(1.25);
                        }
                        ui.separator();
                        if ui.button("Fit").on_hover_text("Fit all content").clicked() {
                            self.reset_view();
                        }
                    });
                });
            });
    }

    fn hint_island(&self, ctx: &egui::Context) {
        let hint = match self.tool {
            Tool::Select => "Click: select · Drag: move · Corner handle: resize · Double-click: edit text · Del: delete",
            Tool::Pen | Tool::Highlighter => "Drag to draw · Ctrl+scroll: zoom · Middle-drag / Space+drag: pan",
            Tool::Eraser => "Click or sweep over anything to erase it",
            Tool::Shape => "Drag to draw the shape",
            Tool::Note => "Click to place a sticky note",
            Tool::Text => "Click to place text",
        };
        egui::Area::new(egui::Id::new("hint_island"))
            .anchor(Align2::LEFT_BOTTOM, vec2(14.0, -14.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(hint)
                        .size(12.0)
                        .color(Color32::from_gray(150)),
                );
            });
    }

    // ---------- canvas ----------

    fn canvas(&mut self, ui: &mut egui::Ui) {
        let rect = ui.available_rect_before_wrap();
        self.last_canvas = rect;
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        let painter = ui.painter().with_clip_rect(rect);

        painter.rect_filled(rect, 0.0, Color32::WHITE);

        // --- zoom & scroll input ---
        if response.hovered() {
            let (zoom_delta, scroll) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta));
            if zoom_delta != 1.0 {
                if let Some(mouse) = response.hover_pos() {
                    let cam = self.camera(rect);
                    let world = cam.to_world(mouse);
                    self.zoom = (self.zoom * zoom_delta).clamp(0.05, 10.0);
                    self.pan = world.to_vec2() - (mouse - rect.min) / self.zoom;
                }
            }
            if scroll != Vec2::ZERO && zoom_delta == 1.0 {
                self.pan -= scroll / self.zoom;
            }
        }
        if response.dragged_by(PointerButton::Middle) {
            self.pan -= response.drag_delta() / self.zoom;
        }

        let cam = self.camera(rect);
        let pointer = response
            .interact_pointer_pos()
            .or_else(|| response.hover_pos());
        let world = pointer.map(|p| cam.to_world(p));
        let space_down = ui.input(|i| i.key_down(Key::Space));

        if space_down {
            if response.dragged_by(PointerButton::Primary) {
                self.pan -= response.drag_delta() / self.zoom;
            }
        } else {
            self.interact(&response, world, &cam, ui);
        }

        // Rebuild after any pan/zoom mutations above.
        let cam = self.camera(rect);
        let world = pointer.map(|p| cam.to_world(p));

        self.paint_grid(&painter, &cam, rect);
        self.paint_elements(&painter, &cam);

        if let Some(s) = &self.current_stroke {
            // Preview with the same smoothing that gets baked on release.
            paint_ink(&painter, &cam, &s.smoothed());
        }
        if let (Some(start), Some(end)) = (self.shape_start, world) {
            if response.dragged_by(PointerButton::Primary) {
                let fill = self
                    .shape_fill
                    .then(|| translucent(self.pen_color, 50));
                paint_shape_screen(
                    &painter,
                    self.shape_kind,
                    cam.to_screen(start),
                    cam.to_screen(end),
                    Stroke::new(self.pen_width * cam.zoom, self.pen_color),
                    fill,
                );
            }
        }

        // Selection highlight + resize handle
        if let Some(idx) = self.selected {
            if idx < self.elements.len() {
                let b = self.elements[idx].bounds();
                let r =
                    Rect::from_min_max(cam.to_screen(b.min), cam.to_screen(b.max)).expand(4.0);
                painter.rect_stroke(r, Rounding::same(3.0), Stroke::new(1.5, ACCENT));
            }
        }
        if let Some(hr) = self.handle_rect(&cam) {
            painter.rect_filled(hr, Rounding::same(2.0), Color32::WHITE);
            painter.rect_stroke(hr, Rounding::same(2.0), Stroke::new(1.5, ACCENT));
        }

        // Eraser cursor
        if self.tool == Tool::Eraser {
            if let Some(p) = response.hover_pos() {
                painter.circle_stroke(p, 16.0, Stroke::new(1.2, Color32::from_gray(120)));
            }
        }

        // Pen/highlighter cursor: a dot previewing the stroke color and width
        if matches!(self.tool, Tool::Pen | Tool::Highlighter) {
            if let Some(p) = response.hover_pos() {
                let (color, width) = if self.tool == Tool::Pen {
                    (self.pen_color, self.pen_width)
                } else {
                    (self.hl_color, self.hl_width)
                };
                let r = (width * cam.zoom * 0.5).max(2.0);
                painter.circle_filled(p, r, color);
                painter.circle_stroke(p, r, Stroke::new(1.0, Color32::from_gray(120)));
            }
        }

        // Text-editing overlay (drawn last => on top, receives input first)
        self.editing_overlay(ui, &cam);

        // Cursor icon
        let cursor = if space_down || self.panning {
            egui::CursorIcon::Grabbing
        } else {
            match self.tool {
                Tool::Select => egui::CursorIcon::Default,
                Tool::Eraser | Tool::Pen | Tool::Highlighter => egui::CursorIcon::None,
                _ => egui::CursorIcon::Crosshair,
            }
        };
        if response.hovered() {
            ui.ctx().set_cursor_icon(cursor);
        }
    }

    /// Velocity-sensitive ink: slow, deliberate strokes lay down bold ink,
    /// fast flicks thin out — like a real felt pen, no pressure hardware needed.
    const INK_BOLD: f32 = 1.45; // width factor when the pen dwells
    const INK_THIN: f32 = 0.60; // width factor at speed
    const INK_V_REF: f32 = 900.0; // screen px/s at which thinning saturates

    /// Current target width factor from pointer speed, smoothed so the
    /// outline doesn't jitter sample to sample.
    fn ink_width_factor(&mut self, ui: &egui::Ui) -> f32 {
        let vel = ui.input(|i| i.pointer.velocity()).length();
        let target =
            Self::INK_THIN + (Self::INK_BOLD - Self::INK_THIN) * (-vel / Self::INK_V_REF).exp();
        self.ink_ema += 0.3 * (target - self.ink_ema);
        self.ink_ema
    }

    fn interact(
        &mut self,
        response: &egui::Response,
        world: Option<Pos2>,
        cam: &Camera,
        ui: &egui::Ui,
    ) {
        match self.tool {
            Tool::Pen | Tool::Highlighter => {
                let (color, width) = if self.tool == Tool::Pen {
                    (self.pen_color, self.pen_width)
                } else {
                    (translucent(self.hl_color, 90), self.hl_width)
                };
                let pen = self.tool == Tool::Pen;
                if response.drag_started_by(PointerButton::Primary) {
                    if let Some(w) = world {
                        // egui only reports drag_started after the pointer has
                        // moved past its click-vs-drag threshold, so `w` is
                        // already a few px from the press. Seed the stroke with
                        // the actual press position to avoid a gap.
                        let origin = ui
                            .input(|i| i.pointer.press_origin())
                            .map(|p| cam.to_world(p))
                            .unwrap_or(w);
                        // The dragged branch below appends this frame's pointer
                        // events, which include the path from the origin here.
                        // The pen lands before it moves: start bold, like ink pooling.
                        self.ink_ema = Self::INK_BOLD;
                        let widths = if pen {
                            vec![width * self.ink_ema]
                        } else {
                            Vec::new()
                        };
                        self.current_stroke = Some(InkStroke {
                            points: vec![origin],
                            color,
                            width,
                            widths,
                        });
                    }
                }
                if response.dragged_by(PointerButton::Primary) {
                    let factor = self.ink_width_factor(ui);
                    // Every OS pointer event this frame, not just the frame's
                    // final position — fast motion otherwise leaves long
                    // straight segments ("cornery" strokes).
                    let mut moves: Vec<Pos2> = ui.input(|i| {
                        i.events
                            .iter()
                            .filter_map(|e| match e {
                                egui::Event::PointerMoved(p) => Some(cam.to_world(*p)),
                                _ => None,
                            })
                            .collect()
                    });
                    if let Some(w) = world {
                        moves.push(w); // fallback for frames without move events
                    }
                    if let Some(stroke) = self.current_stroke.as_mut() {
                        for w in moves {
                            let far_enough = stroke
                                .points
                                .last()
                                .map_or(true, |l| (*l - w).length() * self.zoom > 1.2);
                            if far_enough {
                                stroke.points.push(w);
                                if pen {
                                    stroke.widths.push(width * factor);
                                }
                            }
                        }
                    }
                }
                if response.drag_stopped_by(PointerButton::Primary) {
                    if let Some(stroke) = self.current_stroke.take() {
                        self.snapshot();
                        // Bake the smoothing so rendering, hit-testing and
                        // export all see the rounded curve.
                        self.elements.push(Element::Ink(stroke.smoothed()));
                    }
                }
                if response.clicked() {
                    if let Some(w) = world {
                        self.snapshot();
                        // A deliberate tap gets the bold dwell width.
                        let widths = if pen {
                            vec![width * Self::INK_BOLD]
                        } else {
                            Vec::new()
                        };
                        self.elements.push(Element::Ink(InkStroke {
                            points: vec![w],
                            color,
                            width,
                            widths,
                        }));
                    }
                }
            }

            Tool::Eraser => {
                let radius = 16.0 / self.zoom;
                if response.dragged_by(PointerButton::Primary) || response.clicked() {
                    if let Some(w) = world {
                        if self.elements.iter().any(|e| e.hit(w, radius)) {
                            if !self.erase_active {
                                self.snapshot();
                                self.erase_active = true;
                            }
                            self.elements.retain(|e| !e.hit(w, radius));
                            self.selected = None;
                            self.editing = None;
                        }
                    }
                }
                if !ui.input(|i| i.pointer.primary_down()) {
                    self.erase_active = false;
                }
            }

            Tool::Shape => {
                if response.drag_started_by(PointerButton::Primary) {
                    // Anchor at the actual press position, not where the
                    // pointer is once egui decides this is a drag.
                    self.shape_start = ui
                        .input(|i| i.pointer.press_origin())
                        .map(|p| cam.to_world(p))
                        .or(world);
                }
                if response.drag_stopped_by(PointerButton::Primary) {
                    if let (Some(start), Some(end)) = (self.shape_start.take(), world) {
                        if (end - start).length() * self.zoom > 4.0 {
                            self.snapshot();
                            self.elements.push(Element::Shape(ShapeElem {
                                kind: self.shape_kind,
                                start,
                                end,
                                color: self.pen_color,
                                width: self.pen_width,
                                fill: self.shape_fill,
                            }));
                        }
                    }
                }
            }

            Tool::Note => {
                if response.clicked() {
                    if let Some(w) = world {
                        self.snapshot();
                        let mut n = default_note();
                        n.color = self.note_color;
                        n.pos = w - n.size / 2.0;
                        self.elements.push(Element::Note(n));
                        self.selected = Some(self.elements.len() - 1);
                        self.editing = self.selected;
                        self.pending_focus = true;
                        self.tool = Tool::Select;
                    }
                }
            }

            Tool::Text => {
                if response.clicked() {
                    if let Some(w) = world {
                        self.snapshot();
                        self.elements.push(Element::Text(TextElem {
                            pos: w,
                            text: String::new(),
                            color: self.pen_color,
                            size: self.text_size,
                            measured: Vec2::ZERO,
                        }));
                        self.selected = Some(self.elements.len() - 1);
                        self.editing = self.selected;
                        self.pending_focus = true;
                        self.tool = Tool::Select;
                    }
                }
            }

            Tool::Select => {
                let tol = 6.0 / self.zoom;
                if response.double_clicked() {
                    if let Some(w) = world {
                        if let Some(idx) = self.hit_topmost(w, tol) {
                            if matches!(self.elements[idx], Element::Note(_) | Element::Text(_))
                            {
                                self.snapshot();
                                self.selected = Some(idx);
                                self.editing = Some(idx);
                                self.pending_focus = true;
                            }
                        }
                    }
                } else if response.clicked() {
                    if let Some(w) = world {
                        let hit = self.hit_topmost(w, tol);
                        if self.editing.is_some() && hit != self.editing {
                            self.stop_editing();
                            self.selected = self.hit_topmost(w, tol);
                        } else {
                            self.selected = hit;
                        }
                    }
                }
                if response.drag_started_by(PointerButton::Primary) {
                    let on_handle = matches!(
                        (response.interact_pointer_pos(), self.handle_rect(cam)),
                        (Some(ps), Some(hr)) if hr.expand(4.0).contains(ps)
                    );
                    if on_handle {
                        self.snapshot();
                        self.resizing = true;
                    } else if let Some(w) = world {
                        if let Some(idx) = self.hit_topmost(w, tol) {
                            if self.editing != Some(idx) {
                                self.selected = Some(idx);
                                self.snapshot();
                                self.moving = true;
                            }
                        } else {
                            self.panning = true;
                        }
                    }
                }
                if response.dragged_by(PointerButton::Primary) {
                    let delta = response.drag_delta() / self.zoom;
                    if self.resizing {
                        self.resize_selected(delta);
                    } else if self.moving {
                        if let Some(idx) = self.selected {
                            if idx < self.elements.len() {
                                self.elements[idx].translate(delta);
                            }
                        }
                    } else if self.panning {
                        self.pan -= delta;
                    }
                }
                if response.drag_stopped_by(PointerButton::Primary) {
                    self.moving = false;
                    self.panning = false;
                    self.resizing = false;
                }
            }
        }
    }

    fn paint_grid(&self, painter: &egui::Painter, cam: &Camera, rect: Rect) {
        let mut spacing = 40.0 * cam.zoom;
        while spacing < 20.0 {
            spacing *= 2.0;
        }
        while spacing > 80.0 {
            spacing /= 2.0;
        }
        let g_world = spacing / cam.zoom;
        let dot = Color32::from_gray(212);

        let mut xs = Vec::new();
        let mut k = (cam.pan.x / g_world).floor();
        loop {
            let x = cam.to_screen(pos2(k * g_world, 0.0)).x;
            if x > rect.right() {
                break;
            }
            if x >= rect.left() {
                xs.push(x);
            }
            k += 1.0;
        }
        let mut ys = Vec::new();
        let mut k = (cam.pan.y / g_world).floor();
        loop {
            let y = cam.to_screen(pos2(0.0, k * g_world)).y;
            if y > rect.bottom() {
                break;
            }
            if y >= rect.top() {
                ys.push(y);
            }
            k += 1.0;
        }
        for &x in &xs {
            for &y in &ys {
                painter.circle_filled(pos2(x, y), 1.2, dot);
            }
        }
    }

    fn paint_elements(&mut self, painter: &egui::Painter, cam: &Camera) {
        for i in 0..self.elements.len() {
            let editing_this = self.editing == Some(i);
            match &mut self.elements[i] {
                Element::Ink(s) => paint_ink(painter, cam, s),
                Element::Shape(s) => {
                    let fill = s.fill.then(|| translucent(s.color, 50));
                    paint_shape_screen(
                        painter,
                        s.kind,
                        cam.to_screen(s.start),
                        cam.to_screen(s.end),
                        Stroke::new(s.width * cam.zoom, s.color),
                        fill,
                    );
                }
                Element::Note(n) => {
                    let r = Rect::from_min_size(cam.to_screen(n.pos), n.size * cam.zoom);
                    let rounding = Rounding::same(4.0);
                    painter.rect_filled(
                        r.translate(vec2(2.0, 3.0) * cam.zoom),
                        rounding,
                        Color32::from_black_alpha(25),
                    );
                    painter.rect_filled(r, rounding, n.color);
                    if !editing_this && !n.text.is_empty() {
                        let pad = 8.0 * cam.zoom;
                        let text_color = contrast_color(n.color);
                        let clip = painter.with_clip_rect(r.shrink(pad * 0.5));
                        let galley = clip.layout(
                            n.text.clone(),
                            FontId::proportional(16.0 * cam.zoom),
                            text_color,
                            (n.size.x - 16.0) * cam.zoom,
                        );
                        clip.galley(r.min + vec2(pad, pad), galley, text_color);
                    }
                }
                Element::Text(t) => {
                    if !editing_this && !t.text.is_empty() {
                        let galley = painter.layout(
                            t.text.clone(),
                            FontId::proportional(t.size * cam.zoom),
                            t.color,
                            f32::INFINITY,
                        );
                        t.measured = galley.size() / cam.zoom;
                        painter.galley(cam.to_screen(t.pos), galley, t.color);
                    }
                }
                Element::Image(img) => {
                    if img.id == 0 {
                        img.id = hash_bytes(&img.data);
                    }
                    let tex = self
                        .textures
                        .entry(img.id)
                        .or_insert_with(|| load_texture(painter.ctx(), img.id, &img.data));
                    let r = Rect::from_min_size(cam.to_screen(img.pos), img.size * cam.zoom);
                    match tex {
                        Some(t) => {
                            painter.image(
                                t.id(),
                                r,
                                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        }
                        None => {
                            painter.rect_filled(r, Rounding::same(4.0), Color32::from_gray(232));
                            painter.text(
                                r.center(),
                                Align2::CENTER_CENTER,
                                "image?",
                                FontId::proportional(14.0),
                                Color32::from_gray(120),
                            );
                        }
                    }
                }
            }
        }
    }

    fn editing_overlay(&mut self, ui: &mut egui::Ui, cam: &Camera) {
        let Some(idx) = self.editing else { return };
        if idx >= self.elements.len() {
            self.editing = None;
            return;
        }
        let mut changed = false;
        let mut focus_target = None;
        match &mut self.elements[idx] {
            Element::Note(n) => {
                let r = Rect::from_min_size(cam.to_screen(n.pos), n.size * cam.zoom)
                    .shrink(8.0 * cam.zoom);
                let text_color = contrast_color(n.color);
                let edit = TextEdit::multiline(&mut n.text)
                    .frame(false)
                    .font(FontId::proportional(16.0 * cam.zoom))
                    .text_color(text_color)
                    .desired_width(f32::INFINITY);
                let resp = ui.put(r, edit);
                changed = resp.changed();
                focus_target = Some(resp);
            }
            Element::Text(t) => {
                let size =
                    vec2(t.measured.x.max(200.0), t.measured.y.max(t.size * 1.4)) * cam.zoom;
                let r = Rect::from_min_size(cam.to_screen(t.pos), size);
                let edit = TextEdit::multiline(&mut t.text)
                    .frame(false)
                    .font(FontId::proportional(t.size * cam.zoom))
                    .text_color(t.color)
                    .desired_width(f32::INFINITY);
                let resp = ui.put(r, edit);
                changed = resp.changed();
                focus_target = Some(resp);
            }
            _ => {
                self.editing = None;
            }
        }
        if changed {
            self.dirty = true;
        }
        if self.pending_focus {
            if let Some(resp) = focus_target {
                resp.request_focus();
            }
            self.pending_focus = false;
        }
    }
}

fn dock_key(d: Dock) -> &'static str {
    match d {
        Dock::Bottom => "bottom",
        Dock::Top => "top",
        Dock::Left => "left",
        Dock::Right => "right",
    }
}

/// Lay controls out inline (already inside a horizontal row) or as a
/// wrapping row inside a vertical panel.
fn wrap_group(ui: &mut egui::Ui, vertical: bool, add: impl FnOnce(&mut egui::Ui)) {
    if vertical {
        ui.horizontal_wrapped(add);
    } else {
        add(ui);
    }
}

/// A row of preset color swatches plus the custom color-picker button.
fn swatches(ui: &mut egui::Ui, colors: &[Color32], current: &mut Color32) {
    for &c in colors {
        if color_swatch(ui, c, *current == c) {
            *current = c;
        }
    }
    ui.color_edit_button_srgba(current)
        .on_hover_text("Custom color");
}

// ---------- painting helpers ----------

fn translucent(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn hash_bytes(data: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    data.hash(&mut h);
    h.finish().max(1)
}

fn load_texture(ctx: &egui::Context, id: u64, data: &[u8]) -> Option<TextureHandle> {
    let img = image::load_from_memory(data).ok()?;
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Some(ctx.load_texture(format!("img-{id}"), color, egui::TextureOptions::LINEAR))
}

fn paint_ink(painter: &egui::Painter, cam: &Camera, s: &InkStroke) {
    if s.points.len() == 1 {
        let w = s.widths.first().copied().unwrap_or(s.width);
        painter.circle_filled(
            cam.to_screen(s.points[0]),
            (w / 2.0).max(0.5) * cam.zoom,
            s.color,
        );
    } else if s.widths.len() == s.points.len() && s.color.a() == 255 {
        // Velocity-sensitive ink: each segment at its own width, with filled
        // circles at every point as round caps/joints so seams don't show.
        // (Opaque colors only — overlaps would double-blend translucent ink.)
        let pts: Vec<Pos2> = s.points.iter().map(|p| cam.to_screen(*p)).collect();
        for i in 0..pts.len() - 1 {
            let w = (s.widths[i] + s.widths[i + 1]) * 0.5 * cam.zoom;
            painter.line_segment([pts[i], pts[i + 1]], Stroke::new(w, s.color));
        }
        for (p, w) in pts.iter().zip(&s.widths) {
            painter.circle_filled(*p, (w * 0.5 * cam.zoom).max(0.5), s.color);
        }
    } else {
        let pts: Vec<Pos2> = s.points.iter().map(|p| cam.to_screen(*p)).collect();
        painter.add(egui::Shape::line(
            pts,
            Stroke::new(s.width * cam.zoom, s.color),
        ));
    }
}

fn paint_shape_screen(
    painter: &egui::Painter,
    kind: ShapeKind,
    a: Pos2,
    b: Pos2,
    stroke: Stroke,
    fill: Option<Color32>,
) {
    let r = Rect::from_two_pos(a, b);
    match kind {
        ShapeKind::Rect => {
            if let Some(f) = fill {
                painter.rect_filled(r, Rounding::same(2.0), f);
            }
            painter.rect_stroke(r, Rounding::same(2.0), stroke);
        }
        ShapeKind::Ellipse => {
            painter.add(egui::epaint::EllipseShape {
                center: r.center(),
                radius: r.size() / 2.0,
                fill: fill.unwrap_or(Color32::TRANSPARENT),
                stroke,
            });
        }
        ShapeKind::Line => {
            painter.line_segment([a, b], stroke);
        }
        ShapeKind::Arrow | ShapeKind::DoubleArrow => {
            painter.line_segment([a, b], stroke);
            draw_arrow_head(painter, a, b, stroke);
            if kind == ShapeKind::DoubleArrow {
                draw_arrow_head(painter, b, a, stroke);
            }
        }
        kind => {
            if let Some(pts) = polygon_points(kind, r) {
                painter.add(egui::Shape::convex_polygon(
                    pts,
                    fill.unwrap_or(Color32::TRANSPARENT),
                    stroke,
                ));
            }
        }
    }
}

fn draw_arrow_head(painter: &egui::Painter, a: Pos2, b: Pos2, stroke: Stroke) {
    let v = b - a;
    if v.length() <= 1.0 {
        return;
    }
    let dir = v.normalized();
    let head = 12.0 + stroke.width * 2.0;
    let rot = |v: Vec2, ang: f32| {
        let (s, c) = ang.sin_cos();
        vec2(c * v.x - s * v.y, s * v.x + c * v.y)
    };
    for ang in [0.5f32, -0.5] {
        let p = b - rot(dir, ang) * head;
        painter.line_segment([b, p], stroke);
    }
}

// ---------- custom-drawn toolbar icons ----------

fn tool_button(
    ui: &mut egui::Ui,
    selected: bool,
    tooltip: &str,
    icon: impl FnOnce(&egui::Painter, Rect, Color32),
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click());
    let bg = if selected {
        ACCENT_BG
    } else if resp.hovered() {
        Color32::from_gray(238)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, Rounding::same(10.0), bg);
    let icon_color = if selected {
        Color32::from_rgb(0, 95, 184)
    } else {
        Color32::from_gray(70)
    };
    icon(ui.painter(), rect.shrink(9.0), icon_color);
    resp.on_hover_text(tooltip)
}

fn shape_kind_button(ui: &mut egui::Ui, kind: ShapeKind, selected: bool, tooltip: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
    let bg = if selected {
        ACCENT_BG
    } else if resp.hovered() {
        Color32::from_gray(238)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, Rounding::same(8.0), bg);
    let icon = rect.shrink(7.0);
    let c = if selected {
        Color32::from_rgb(0, 95, 184)
    } else {
        Color32::from_gray(70)
    };
    let (a, b) = match kind {
        ShapeKind::Line | ShapeKind::Arrow | ShapeKind::DoubleArrow => {
            (icon.left_bottom(), icon.right_top())
        }
        _ => (icon.min, icon.max),
    };
    paint_shape_screen(ui.painter(), kind, a, b, Stroke::new(1.5, c), None);
    resp.on_hover_text(tooltip).clicked()
}

fn color_swatch(ui: &mut egui::Ui, color: Color32, selected: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
    let rounding = Rounding::same(5.0);
    ui.painter().rect_filled(rect, rounding, color);
    let stroke = if selected {
        Stroke::new(2.0, ACCENT)
    } else {
        Stroke::new(1.0, Color32::from_gray(160))
    };
    ui.painter()
        .rect_stroke(rect.expand(if selected { 2.0 } else { 0.0 }), rounding, stroke);
    resp.clicked()
}

fn icon_grip(p: &egui::Painter, r: Rect, c: Color32) {
    for iy in 0..3 {
        for ix in 0..2 {
            let x = r.left() + r.width() * (0.32 + ix as f32 * 0.36);
            let y = r.top() + r.height() * (0.2 + iy as f32 * 0.3);
            p.circle_filled(pos2(x, y), 1.5, c);
        }
    }
}

fn icon_select(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.5, c);
    for (a, b) in [
        (r.left_top(), r.right_top()),
        (r.right_top(), r.right_bottom()),
        (r.right_bottom(), r.left_bottom()),
        (r.left_bottom(), r.left_top()),
    ] {
        p.extend(egui::Shape::dashed_line(&[a, b], s, 3.0, 3.0));
    }
}

/// Pen with its nib tinted in the currently selected ink color,
/// plus an ink underline bar (Office-style).
fn icon_pen(p: &egui::Painter, r: Rect, body: Color32, ink: Color32) {
    let tip = r.left_bottom() + vec2(1.0, -1.0);
    let top = r.right_top() + vec2(-1.0, 1.0);
    let dir = (top - tip).normalized();
    let perp = vec2(-dir.y, dir.x);
    let heel = tip + dir * (r.width() * 0.40);
    // colored nib
    p.add(egui::Shape::convex_polygon(
        vec![tip, heel + perp * 3.0, heel - perp * 3.0],
        ink,
        Stroke::NONE,
    ));
    // neutral shaft
    p.line_segment([heel, top], Stroke::new(3.0, body));
    // ink underline
    p.line_segment(
        [
            pos2(r.left(), r.bottom() + 5.0),
            pos2(r.right(), r.bottom() + 5.0),
        ],
        Stroke::new(3.0, ink),
    );
}

/// Highlighter whose band + underline show the selected highlight color.
fn icon_highlighter(p: &egui::Painter, r: Rect, body: Color32, band: Color32) {
    p.line_segment(
        [r.left_bottom(), r.right_top()],
        Stroke::new(7.0, translucent(band, 120)),
    );
    p.line_segment([r.left_bottom(), r.right_top()], Stroke::new(2.0, body));
    p.line_segment(
        [
            pos2(r.left(), r.bottom() + 5.0),
            pos2(r.right(), r.bottom() + 5.0),
        ],
        Stroke::new(3.0, translucent(band, 200)),
    );
}

fn icon_eraser(p: &egui::Painter, r: Rect, c: Color32) {
    let pts = vec![
        pos2(r.left() + r.width() * 0.3, r.top()),
        pos2(r.right(), r.top()),
        pos2(r.right() - r.width() * 0.3, r.bottom()),
        pos2(r.left(), r.bottom()),
    ];
    p.add(egui::Shape::convex_polygon(
        pts,
        translucent(c, 40),
        Stroke::new(1.5, c),
    ));
}

fn icon_shapes(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.6, c);
    let sq = Rect::from_min_size(r.min, r.size() * 0.6);
    p.rect_stroke(sq, Rounding::same(2.0), s);
    p.circle_stroke(
        pos2(r.right() - r.width() * 0.28, r.bottom() - r.height() * 0.28),
        r.width() * 0.28,
        s,
    );
}

/// Sticky note filled with the currently selected note color.
fn icon_note(p: &egui::Painter, r: Rect, fill: Color32) {
    p.rect_filled(r, Rounding::same(2.0), fill);
    let fold = r.width() * 0.35;
    let darker = Color32::from_rgb(
        (fill.r() as f32 * 0.82) as u8,
        (fill.g() as f32 * 0.78) as u8,
        (fill.b() as f32 * 0.60) as u8,
    );
    p.add(egui::Shape::convex_polygon(
        vec![
            pos2(r.right() - fold, r.bottom()),
            pos2(r.right(), r.bottom() - fold),
            pos2(r.right(), r.bottom()),
        ],
        darker,
        Stroke::NONE,
    ));
}

fn icon_text(p: &egui::Painter, r: Rect, c: Color32) {
    p.text(
        r.center(),
        Align2::CENTER_CENTER,
        "T",
        FontId::proportional(r.height() * 1.15),
        c,
    );
}

fn icon_image(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.5, c);
    p.rect_stroke(r, Rounding::same(2.0), s);
    p.circle_filled(
        pos2(r.left() + r.width() * 0.3, r.top() + r.height() * 0.3),
        r.width() * 0.09,
        c,
    );
    let base = r.bottom() - 1.5;
    let peak = pos2(r.left() + r.width() * 0.45, r.top() + r.height() * 0.45);
    p.line_segment([pos2(r.left() + 1.5, base), peak], s);
    p.line_segment([peak, pos2(r.right() - 1.5, base)], s);
}

// ---------- eframe glue ----------

impl eframe::App for WhiteboardApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_dropped_files(ctx);
        self.handle_shortcuts(ctx);
        egui::TopBottomPanel::top("menubar").show(ctx, |ui| self.menu_bar(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::none())
            .show(ctx, |ui| self.canvas(ui));
        self.options_island(ctx);
        self.tool_island(ctx);
        self.zoom_island(ctx);
        self.hint_island(ctx);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, "settings", &self.settings());
    }
}
