use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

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
    #[serde(default)]
    autosave: bool,
    #[serde(default = "default_autosave_secs")]
    autosave_secs: u64,
}

const AUTOSAVE_INTERVALS: [(u64, &str); 4] = [
    (30, "Every 30 seconds"),
    (60, "Every minute"),
    (300, "Every 5 minutes"),
    (600, "Every 10 minutes"),
];

fn default_autosave_secs() -> u64 {
    60
}

/// TEMPORARY diagnostic (toggle with F9, or *View → Input probe*).
///
/// Shows the raw egui input stream so we can see how a pen actually reaches
/// the app: whether it arrives as `Touch` events (Windows pointer path) or as
/// ordinary pointer events (tablet running in mouse mode), whether it carries
/// pressure, and — the important one — whether there is any hover position
/// before the pen makes contact.
///
/// Delete this once the pen input path is settled.
#[derive(Default)]
struct InputProbe {
    on: bool,
    log: VecDeque<String>,
    touches: usize,
    moves: usize,
    buttons: usize,
    gone: usize,
    last_force: Option<f32>,
    max_force: f32,
    devices: BTreeSet<String>,
    /// Did we ever see a hover position while nothing was pressed?
    hover_without_contact: bool,
}

impl InputProbe {
    const LOG_MAX: usize = 26;

    fn push(&mut self, line: String) {
        if self.log.len() >= Self::LOG_MAX {
            self.log.pop_front();
        }
        self.log.push_back(line);
    }

    fn capture(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.key_pressed(Key::F9)) {
            self.on = !self.on;
        }
        if !self.on {
            return;
        }
        let down = ctx.input(|i| i.pointer.any_down());
        if !down && ctx.pointer_hover_pos().is_some() {
            self.hover_without_contact = true;
        }

        let events = ctx.input(|i| i.events.clone());
        let mut moved = 0usize;
        for e in &events {
            match e {
                egui::Event::Touch {
                    device_id,
                    id,
                    phase,
                    pos,
                    force,
                } => {
                    self.touches += 1;
                    self.devices.insert(format!("{device_id:?}"));
                    if let Some(f) = force {
                        self.last_force = Some(*f);
                        self.max_force = self.max_force.max(*f);
                    }
                    let f = force
                        .map(|f| format!("{f:.3}"))
                        .unwrap_or_else(|| "None".to_owned());
                    self.push(format!(
                        "Touch {phase:?} {id:?} ({:.0},{:.0}) force={f}",
                        pos.x, pos.y
                    ));
                }
                egui::Event::PointerButton { pos, pressed, .. } => {
                    self.buttons += 1;
                    let s = if *pressed { "DOWN" } else { "UP" };
                    self.push(format!("PointerButton {s} ({:.0},{:.0})", pos.x, pos.y));
                }
                egui::Event::PointerGone => {
                    self.gone += 1;
                    self.push("PointerGone".to_owned());
                }
                egui::Event::PointerMoved(_) => {
                    moved += 1;
                    self.moves += 1;
                }
                _ => {}
            }
        }
        if moved > 0 {
            self.push(format!("PointerMoved x{moved}"));
        }
    }

    /// Plain-text dump of everything the probe knows, for pasting back from
    /// whichever machine actually has the pen.
    fn report(&self, hover: Option<Pos2>, down: bool) -> String {
        let mut s = String::from("=== Rustic Whiteboard input probe ===\n");
        s.push_str(&format!(
            "hover_pos          {}\n",
            match hover {
                Some(p) => format!("({:.0}, {:.0})", p.x, p.y),
                None => "None".to_owned(),
            }
        ));
        s.push_str(&format!("pointer down       {down}\n"));
        s.push_str(&format!(
            "hover w/o contact  {}\n",
            if self.hover_without_contact {
                "YES"
            } else {
                "no"
            }
        ));
        s.push_str(&format!("Touch events       {}\n", self.touches));
        s.push_str(&format!("PointerMoved       {}\n", self.moves));
        s.push_str(&format!("PointerButton      {}\n", self.buttons));
        s.push_str(&format!("PointerGone        {}\n", self.gone));
        s.push_str(&format!(
            "force last / max   {} / {:.3}\n",
            self.last_force
                .map(|f| format!("{f:.3}"))
                .unwrap_or_else(|| "None".to_owned()),
            self.max_force
        ));
        s.push_str(&format!("touch devices      {:?}\n", self.devices));
        s.push_str("--- event stream ---\n");
        for line in &self.log {
            s.push_str(line);
            s.push('\n');
        }
        s
    }

    fn ui(&mut self, ctx: &egui::Context) {
        if !self.on {
            return;
        }
        let hover = ctx.pointer_hover_pos();
        let down = ctx.input(|i| i.pointer.any_down());
        let mut open = true;
        egui::Window::new("Input probe — View menu to toggle")
            .open(&mut open)
            .default_pos(pos2(20.0, 70.0))
            .default_width(360.0)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(
                        "PEN TEST — put the mouse down first.\n\
                         1. Tap 'Reset counters' with the pen.\n\
                         2. Hover the pen close WITHOUT touching — watch hover_pos.\n\
                         3. Draw a slow stroke, pressing hard then soft.\n\
                         4. Screenshot this panel.",
                    )
                    .italics(),
                );
                ui.separator();
                let hov = match hover {
                    Some(p) => format!("({:.0}, {:.0})", p.x, p.y),
                    None => "None".to_owned(),
                };
                ui.monospace(format!("hover_pos          {hov}"));
                ui.monospace(format!("pointer down       {down}"));
                ui.monospace(format!(
                    "hover w/o contact  {}   (since reset)",
                    if self.hover_without_contact {
                        "YES"
                    } else {
                        "no"
                    }
                ));
                ui.separator();
                ui.monospace(format!("Touch events       {}", self.touches));
                ui.monospace(format!("PointerMoved       {}", self.moves));
                ui.monospace(format!("PointerButton      {}", self.buttons));
                ui.monospace(format!("PointerGone        {}", self.gone));
                let lf = self
                    .last_force
                    .map(|f| format!("{f:.3}"))
                    .unwrap_or_else(|| "None".to_owned());
                ui.monospace(format!("force last / max   {lf} / {:.3}", self.max_force));
                ui.monospace(format!("touch devices      {:?}", self.devices));
                ui.separator();
                ui.label(RichText::new("event stream (newest last)").weak());
                egui::ScrollArea::vertical()
                    .max_height(260.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for line in &self.log {
                            ui.monospace(line);
                        }
                    });
                ui.horizontal(|ui| {
                    if ui.button("Reset counters").clicked() {
                        let on = self.on;
                        *self = InputProbe::default();
                        self.on = on;
                    }
                    if ui.button("Copy report").clicked() {
                        let report = self.report(hover, down);
                        ui.output_mut(|o| o.copied_text = report);
                    }
                });
            });
        if !open {
            self.on = false;
        }
    }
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
    /// Smoothed width factor for the in-progress pen stroke.
    ink_ema: f32,
    /// Has the current stroke seen real stylus pressure? Decided per stroke, so
    /// switching between pen and mouse picks the right source each time.
    pressure_seen: bool,
    shape_start: Option<Pos2>,
    selected: Option<usize>,
    editing: Option<usize>,
    pending_focus: bool,
    erase_active: bool,
    /// Previous eraser position (world), so we can erase along the sweep.
    erase_prev: Option<Pos2>,
    moving: bool,
    /// Elements riding along with the element being dragged — the contents of
    /// a sticky note travel with the note.
    move_group: Vec<usize>,
    panning: bool,
    resizing: bool,
    last_canvas: Rect,
    textures: HashMap<u64, Option<TextureHandle>>,

    file: Option<PathBuf>,
    dirty: bool,
    status_msg: Option<String>,
    /// TEMPORARY: pen/touch input diagnostic. Remove with `InputProbe`.
    probe: InputProbe,

    autosave: bool,
    autosave_secs: u64,
    /// When the autosave timer last fired (or was last reset).
    last_autosave: Instant,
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
            pressure_seen: false,
            shape_start: None,
            selected: None,
            editing: None,
            pending_focus: false,
            erase_active: false,
            erase_prev: None,
            moving: false,
            move_group: Vec::new(),
            panning: false,
            resizing: false,
            last_canvas: Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0)),
            textures: HashMap::new(),
            file: None,
            dirty: false,
            status_msg: None,
            probe: InputProbe::default(),
            autosave: false,
            autosave_secs: default_autosave_secs(),
            last_autosave: Instant::now(),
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
                app.autosave = s.autosave;
                app.autosave_secs = s.autosave_secs.max(5);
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
            autosave: self.autosave,
            autosave_secs: self.autosave_secs,
        }
    }

    fn autosave_label(&self) -> String {
        AUTOSAVE_INTERVALS
            .iter()
            .find(|(s, _)| *s == self.autosave_secs)
            .map(|(_, l)| l.to_lowercase())
            .unwrap_or_else(|| format!("every {}s", self.autosave_secs))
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

    /// Indices of the elements written on the sticky note at `idx`: anything
    /// drawn after it (so, on top) that sits entirely within its bounds. These
    /// move with the note, so dragging it doesn't leave your notes behind.
    ///
    /// Full containment rather than mere overlap, deliberately — a long stroke
    /// that just happens to cross a note isn't part of it.
    fn note_contents(&self, idx: usize) -> Vec<usize> {
        let Some(Element::Note(n)) = self.elements.get(idx) else {
            return Vec::new();
        };
        let note = Rect::from_min_size(n.pos, n.size).expand(2.0);
        ((idx + 1)..self.elements.len())
            .filter(|&j| {
                let b = self.elements[j].bounds();
                b.is_positive() && note.contains(b.min) && note.contains(b.max)
            })
            .collect()
    }

    /// Rub out the area swept between two world points.
    ///
    /// Ink is erased where the eraser actually passes, splitting a stroke into
    /// the pieces that survive. Everything else — shapes, notes, text, images —
    /// can't be cut in half, so those are removed whole when touched.
    fn erase_area(&mut self, from: Pos2, to: Pos2, radius: f32) {
        let mut changed = false;
        let mut kept: Vec<Element> = Vec::with_capacity(self.elements.len());
        for elem in &self.elements {
            match elem {
                Element::Ink(s) => {
                    let pieces = s.erase_along(from, to, radius);
                    let untouched =
                        pieces.len() == 1 && pieces[0].points.len() == s.points.len();
                    if !untouched {
                        changed = true;
                    }
                    kept.extend(pieces.into_iter().map(Element::Ink));
                }
                other => {
                    if other.hit(to, radius) || other.hit(from, radius) {
                        changed = true;
                    } else {
                        kept.push(other.clone());
                    }
                }
            }
        }
        if !changed {
            return;
        }
        // One undo step per eraser gesture, not per frame.
        if !self.erase_active {
            self.snapshot();
            self.erase_active = true;
        } else {
            self.dirty = true;
        }
        self.elements = kept;
        self.selected = None;
        self.editing = None;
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
        match self.write_board(&path) {
            Ok(()) => {
                self.file = Some(path);
                self.dirty = false;
                self.last_autosave = Instant::now();
                self.status_msg = None;
            }
            Err(e) => self.status_msg = Some(format!("Save failed: {e}")),
        }
    }

    /// Serialize the board to `path`. No dialogs, no state changes.
    fn write_board(&self, path: &Path) -> Result<(), String> {
        let board = BoardFile {
            version: 2,
            elements: self.elements.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&board).map_err(|e| e.to_string())?;
        std::fs::write(path, bytes).map_err(|e| e.to_string())
    }

    /// Save silently on the autosave timer. Only ever writes over the board's
    /// existing file — an unsaved board is left alone rather than prompting.
    fn autosave_tick(&mut self, ctx: &egui::Context) {
        if !self.autosave {
            return;
        }
        let interval = Duration::from_secs(self.autosave_secs.max(5));
        // Keep the frame loop alive so the timer fires while the app sits idle.
        if self.dirty && self.file.is_some() {
            ctx.request_repaint_after(interval);
        }
        if !self.dirty || self.last_autosave.elapsed() < interval {
            return;
        }
        // Don't write mid-gesture — wait for the stroke/drag to finish.
        if self.current_stroke.is_some()
            || self.moving
            || self.resizing
            || self.shape_start.is_some()
        {
            return;
        }
        let Some(path) = self.file.clone() else {
            return;
        };
        self.last_autosave = Instant::now();
        match self.write_board(&path) {
            Ok(()) => {
                self.dirty = false;
                self.status_msg = None;
            }
            Err(e) => self.status_msg = Some(format!("Auto-save failed: {e}")),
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
                self.last_autosave = Instant::now();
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
        self.last_autosave = Instant::now();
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
                // No arrow glyph in the label — egui draws its own submenu arrow.
                ui.menu_button(
                    if self.autosave {
                        "Auto-save: On"
                    } else {
                        "Auto-save: Off"
                    },
                    |ui| {
                        if ui.checkbox(&mut self.autosave, "Auto-save").changed() {
                            self.last_autosave = Instant::now();
                            self.status_msg = Some(if self.autosave {
                                format!("Auto-save on — {}", self.autosave_label())
                            } else {
                                "Auto-save off".to_owned()
                            });
                        }
                        ui.separator();
                        for (secs, label) in AUTOSAVE_INTERVALS {
                            if ui
                                .selectable_label(self.autosave_secs == secs, label)
                                .clicked()
                            {
                                self.autosave_secs = secs;
                                self.last_autosave = Instant::now();
                                ui.close_menu();
                            }
                        }
                        if self.file.is_none() {
                            ui.separator();
                            ui.weak(
                                "Save the board once first — auto-save\nreuses that file and never prompts.",
                            );
                        }
                    },
                );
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
                // TEMPORARY: pen/touch input diagnostic.
                if ui
                    .selectable_label(self.probe.on, "Input probe")
                    .clicked()
                {
                    self.probe.on = !self.probe.on;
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
                cursor_ring(&painter, p, 16.0);
            }
        }

        // Pen/highlighter cursor: just the hotspot dot, previewing the stroke
        // colour and width. The tool itself is identified by the toolbar, not
        // by anything hanging off the cursor.
        if matches!(self.tool, Tool::Pen | Tool::Highlighter) {
            if let Some(p) = response.hover_pos() {
                let (color, width) = if self.tool == Tool::Pen {
                    (self.pen_color, self.pen_width)
                } else {
                    (self.hl_color, self.hl_width)
                };
                // True stroke radius, so the dot is the size of the mark it makes.
                let r = (width * cam.zoom * 0.5).clamp(1.5, 120.0);
                cursor_dot(&painter, p, r, color);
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
    const INK_BOLD: f32 = 1.45; // width factor when the pen dwells / presses hard
    const INK_THIN: f32 = 0.60; // width factor at speed / feather touch
    const INK_V_REF: f32 = 900.0; // screen px/s at which thinning saturates
    /// Normal handwriting sits low on a stylus' pressure range, so pull the
    /// mid-range up rather than mapping pressure straight through.
    const INK_GAMMA: f32 = 0.65;

    /// Real stylus pressure reported this frame, if the device sends any.
    ///
    /// Windows delivers pen input as touch events carrying `force`; a mouse
    /// sends none at all, and a pen with no pressure sensor reports a flat
    /// zero. Both of those are rejected here, which is what leaves the
    /// velocity simulation in charge.
    fn pen_force(ui: &egui::Ui) -> Option<f32> {
        ui.input(|i| {
            i.events.iter().rev().find_map(|e| match e {
                egui::Event::Touch {
                    force: Some(f),
                    phase: egui::TouchPhase::Start | egui::TouchPhase::Move,
                    ..
                } if *f > 0.0 => Some(*f),
                _ => None,
            })
        })
    }

    /// Current target width factor, smoothed so the outline doesn't jitter
    /// sample to sample. Prefers real pen pressure and falls back to the
    /// velocity simulation when the hardware doesn't report any.
    fn ink_width_factor(&mut self, ui: &egui::Ui) -> f32 {
        let target = if let Some(f) = Self::pen_force(ui) {
            self.pressure_seen = true;
            Self::INK_THIN
                + (Self::INK_BOLD - Self::INK_THIN) * f.clamp(0.0, 1.0).powf(Self::INK_GAMMA)
        } else if self.pressure_seen {
            // Pressure is driving this stroke but this frame carried no sample.
            // Hold steady rather than letting velocity fight the pen.
            self.ink_ema
        } else {
            let vel = ui.input(|i| i.pointer.velocity()).length();
            Self::INK_THIN + (Self::INK_BOLD - Self::INK_THIN) * (-vel / Self::INK_V_REF).exp()
        };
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
                        // Re-decide pressure vs velocity for each new stroke.
                        self.pressure_seen = false;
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
                        // Erase along the sweep since the last sample, so a fast
                        // drag doesn't leave untouched gaps between frames.
                        let from = self.erase_prev.unwrap_or(w);
                        self.erase_area(from, w, radius);
                        self.erase_prev = Some(w);
                    }
                }
                if !ui.input(|i| i.pointer.primary_down()) {
                    self.erase_active = false;
                    self.erase_prev = None;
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
                                self.move_group = self.note_contents(idx);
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
                            // Anything written on a sticky note travels with it.
                            for &j in &self.move_group {
                                if j < self.elements.len() {
                                    self.elements[j].translate(delta);
                                }
                            }
                        }
                    } else if self.panning {
                        self.pan -= delta;
                    }
                }
                if response.drag_stopped_by(PointerButton::Primary) {
                    self.moving = false;
                    self.move_group.clear();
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

// ---------- canvas cursors ----------
//
// Every cursor part is drawn twice: a light halo underneath, then the shape on
// top. That keeps it legible over dark ink, photos and sticky notes alike, and
// makes it obviously a cursor rather than something drawn on the board.

const CURSOR_HALO: Color32 = Color32::from_rgb(255, 255, 255);
const CURSOR_EDGE: Color32 = Color32::from_rgb(70, 70, 70);

/// The hotspot dot: a filled disc in the stroke colour, wrapped in a white
/// band and a thin dark rim. Those highlighted edges are what separate it from
/// an identical blob of ink already on the board.
fn cursor_dot(p: &egui::Painter, c: Pos2, r: f32, color: Color32) {
    p.circle_filled(c, r + 1.3, CURSOR_HALO);
    p.circle_stroke(c, r + 1.3, Stroke::new(0.7, CURSOR_EDGE));
    p.circle_filled(c, r, color);
}

/// Hollow ring showing the eraser's reach.
fn cursor_ring(p: &egui::Painter, c: Pos2, r: f32) {
    p.circle_stroke(c, r, Stroke::new(3.0, CURSOR_HALO));
    p.circle_stroke(c, r, Stroke::new(1.4, CURSOR_EDGE));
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
/// An actual pen: nib in the ink colour, a collar, then a barrel with a
/// squared-off cap. Drawn as outlined bodies rather than a bare shaft so it
/// never reads as an arrow.
fn icon_pen(p: &egui::Painter, r: Rect, body: Color32, ink: Color32) {
    let tip = r.left_bottom() + vec2(1.5, -1.5);
    let top = r.right_top() + vec2(-1.5, 1.5);
    let dir = (top - tip).normalized();
    let n = vec2(-dir.y, dir.x);
    let len = (top - tip).length();
    let outline = Stroke::new(1.3, body);

    let nib_base = tip + dir * (len * 0.26);
    let collar = tip + dir * (len * 0.36);

    // Barrel, tapering very slightly towards the cap.
    p.add(egui::Shape::convex_polygon(
        vec![
            collar + n * 3.4,
            top + n * 2.8,
            top - n * 2.8,
            collar - n * 3.4,
        ],
        Color32::TRANSPARENT,
        outline,
    ));
    // Collar between barrel and nib.
    p.add(egui::Shape::convex_polygon(
        vec![
            nib_base + n * 3.1,
            collar + n * 3.4,
            collar - n * 3.4,
            nib_base - n * 3.1,
        ],
        Color32::TRANSPARENT,
        outline,
    ));
    // Nib, filled with the colour it lays down.
    p.add(egui::Shape::convex_polygon(
        vec![tip, nib_base + n * 3.1, nib_base - n * 3.1],
        ink,
        outline,
    ));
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

/// A block eraser held at an angle: a filled rubber end, a collar, and the
/// holder above it. The two-part body is what stops it reading as a plain
/// quadrilateral — i.e. as another shape tool.
fn icon_eraser(p: &egui::Painter, r: Rect, c: Color32) {
    let s = Stroke::new(1.4, c);
    let d = vec2(0.766, -0.643); // tilted, like a hand holding it
    let n = vec2(-d.y, d.x);
    let hw = 4.3;

    let tip = pos2(r.left() + 2.5, r.bottom() - 2.0);
    let collar = tip + d * 7.5;
    let heel = tip + d * 16.0;

    // Rubber end, filled so it reads as the business end.
    p.add(egui::Shape::convex_polygon(
        vec![
            tip + n * hw,
            collar + n * hw,
            collar - n * hw,
            tip - n * hw,
        ],
        translucent(c, 55),
        s,
    ));
    // Holder above the collar, left hollow.
    p.add(egui::Shape::convex_polygon(
        vec![
            collar + n * hw,
            heel + n * hw,
            heel - n * hw,
            collar - n * hw,
        ],
        Color32::TRANSPARENT,
        s,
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
        // TEMPORARY: capture the raw input stream before anything consumes it.
        self.probe.capture(ctx);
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
        self.probe.ui(ctx); // TEMPORARY
        self.autosave_tick(ctx);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, "settings", &self.settings());
    }
}
