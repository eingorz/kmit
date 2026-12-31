//! Draws the overlay. The settings preview uses the same code.

use cosmic_text::{
    Attrs, Buffer, Family, FeatureTag, FontFeatures, FontSystem, Metrics, Shaping, SwashCache,
    Weight, fontdb,
};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, PremultipliedColorU8, Transform};

use crate::config::{Config, Graph, Metric, Style};
use crate::sensors::Sample;
use crate::stats::{COMPARE_MIN_S, Reading};

/// Geist and Geist Mono; the other two for configs made with 0.1.0, which
/// offered them.
const FONTS: [&[u8]; 5] = [
    include_bytes!("../assets/fonts/Geist.ttf"),
    include_bytes!("../assets/fonts/GeistMono.ttf"),
    include_bytes!("../assets/fonts/Inter.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSansCondensed-Regular.ttf"),
    include_bytes!("../assets/fonts/IBMPlexSansCondensed-Medium.ttf"),
];

/// Everything the overlay displays at one moment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Data {
    /// `None` when the window is not redrawing.
    pub reading: Option<Reading>,
    pub average_fps: Option<f64>,
    pub intervals_ms: Vec<f32>,
    pub sensors: Sample,
    /// The line that compares the average with a baseline.
    pub compare: Option<Compare>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Compare {
    /// The average, or the seconds of frames collected while there are too few.
    pub average: Result<f64, u64>,
    pub baseline: Option<f64>,
    /// How old a baseline from an earlier run is.
    pub age: Option<String>,
}

impl Compare {
    /// The average, the change in percent and the baseline's age.
    pub fn texts(&self) -> Vec<String> {
        let mut texts = match self.average {
            Ok(average) => {
                let mut texts = vec![format!("{average:.0}")];
                texts.extend(self.baseline.map(|b| change(average, b)));
                texts
            }
            Err(seconds) => vec!["–".into(), format!("{seconds}/{COMPARE_MIN_S} s")],
        };
        texts.extend(self.age.clone());
        texts
    }
}

/// The sign tells the direction without any colour.
fn change(average: f64, baseline: f64) -> String {
    match ((average / baseline - 1.0) * 100.0).round() as i64 {
        0 => "±0 %".into(),
        p if p > 0 => format!("+{p} %"),
        p => format!("−{} %", -p),
    }
}

pub struct Rendered {
    pub pixmap: Pixmap,
    /// Vertical extent (top, height) of each line; `None` if hidden.
    #[cfg_attr(not(test), allow(dead_code))]
    pub rows: Vec<Option<(f32, f32)>>,
}

#[derive(Clone)]
struct Span {
    text: String,
    size: f32,
    medium: bool,
    /// In em.
    spacing: f32,
    color: Color,
}

/// A number with its unit or name.
struct Cell {
    /// Set to the right of the space reserved for the widest expected text, so
    /// that nothing moves as numbers change.
    value: Span,
    template: &'static str,
    unit: Option<Span>,
    /// Between the value and its unit.
    gap: f32,
}

enum Line {
    /// FPS and frametime, spread from edge to edge.
    Head(Vec<Cell>),
    /// A name and values in columns shared with the other such lines.
    Values {
        label: Span,
        cells: Vec<Cell>,
    },
    Graph,
}

/// A part of the bar: a group of the list with its name.
struct Segment {
    label: Option<Span>,
    /// Empty for the graph.
    cells: Vec<Cell>,
    width: f32,
}

/// Width of the name column and of the value columns, in em.
const LABEL_COLUMN: f32 = 3.0;
const COLUMNS: [f32; 3] = [4.0, 3.4, 4.0];

pub struct Renderer {
    fonts: FontSystem,
    cache: SwashCache,
    /// Family of the frame being drawn.
    family: String,
    system_fonts: bool,
}

impl Renderer {
    pub fn new() -> Self {
        let mut db = fontdb::Database::new();
        for font in FONTS {
            db.load_font_data(font.to_vec());
        }
        Self {
            fonts: FontSystem::new_with_locale_and_db("en-US".into(), db),
            cache: SwashCache::new(),
            family: String::new(),
            system_fonts: false,
        }
    }

    /// `room` is the widest the overlay may be; a bar wraps to fit it.
    pub fn render(
        &mut self,
        config: &Config,
        data: &Data,
        scale: f32,
        room: Option<f32>,
    ) -> Rendered {
        let style = &config.style;
        self.use_family(&style.font);
        let size = style.size.clamp(8.0, 64.0) * scale;
        let rows = config.lines();
        let shown = rows.iter().map(Vec::len).sum::<usize>();
        let bar = config.is_bar();
        let mut lines: Vec<Option<Line>> = rows
            .iter()
            .map(|row| line(row, data, style, size, shown == 1 && data.compare.is_none()))
            .collect();
        if let Some(compare) = &data.compare {
            let line = Some(compare_line(compare, style, size));
            // It takes the place of the plain average, if that is shown.
            match rows.iter().position(|row| row.contains(&Metric::AvgFps)) {
                Some(at) => lines[at] = line,
                None => lines.push(line),
            }
        }
        if bar {
            return self.bar(config, data, lines, size, scale, room);
        }

        let pad_x = (size * 0.875).round();
        let pad_y = (size * 0.75).round();
        let graph_height = (size * config.graph.height.clamp(1.0, 6.0)).round();

        let mut label_column = 0.0f32;
        let mut columns: Vec<f32> = Vec::new();
        for line in lines.iter().flatten() {
            if let Line::Values { label, cells } = line {
                let w = self.text_width(label);
                label_column = label_column.max((LABEL_COLUMN * size).max(w + 0.6 * size));
                for (i, cell) in cells.iter().enumerate() {
                    let w = self.value_width(cell) + 0.6 * size;
                    let w = w.max(COLUMNS.get(i).copied().unwrap_or(4.0) * size);
                    match columns.get_mut(i) {
                        Some(column) => *column = column.max(w),
                        None => columns.push(w),
                    }
                }
            }
        }

        let mut width: f32 = 0.0;
        let mut height: f32 = 0.0;
        let mut extents = Vec::new();
        let mut above: Option<&Line> = None;
        for line in &lines {
            let Some(line) = line else {
                extents.push(None);
                continue;
            };
            let h = match line {
                Line::Graph => {
                    // Alone it is as wide as a full set of columns.
                    width = width.max(size * 11.0);
                    graph_height
                }
                Line::Head(cells) => {
                    let w: f32 = cells.iter().map(|c| self.cell_width(c)).sum();
                    width = width.max(w + 2.0 * size * (cells.len() as f32 - 1.0));
                    if cells.iter().any(|c| c.value.medium) {
                        (size * 2.1).round()
                    } else {
                        (size * 1.35).round()
                    }
                }
                Line::Values { cells, .. } => {
                    let w: f32 = columns[..cells.len()].iter().sum();
                    width = width.max(label_column + w);
                    (size * 1.35).round()
                }
            };
            let gap = match (above, line) {
                (None, _) => 0.0,
                (_, Line::Graph) => size * 0.6,
                (Some(Line::Graph | Line::Head(_)), _) => size * 0.5,
                _ => 0.0,
            };
            height += gap.round();
            extents.push(Some((pad_y + height, h)));
            height += h;
            above = Some(line);
        }

        let empty = height == 0.0;
        let w = (width + pad_x * 2.0).max(3.0 * size).ceil().max(1.0) as u32;
        let h = if empty {
            1
        } else {
            (height + pad_y * 2.0).ceil() as u32
        };
        let mut pixmap = Pixmap::new(w, h).expect("overlay has a non-zero size");
        if empty {
            return Rendered {
                pixmap,
                rows: extents,
            };
        }
        background(&mut pixmap, style, style.radius * scale);
        let width = w as f32 - pad_x * 2.0;

        for (line, extent) in lines.iter().zip(&extents) {
            let (Some(line), Some((top, height))) = (line, *extent) else {
                continue;
            };
            match line {
                Line::Graph => graph(
                    &mut pixmap,
                    &data.intervals_ms,
                    style,
                    &config.graph,
                    (pad_x, top, width, height),
                    size,
                ),
                Line::Head(cells) => {
                    let largest = cells.iter().map(|c| c.value.size).fold(0.0, f32::max);
                    let baseline = (top + height / 2.0 + largest * 0.355).round();
                    for (i, cell) in cells.iter().enumerate() {
                        // The last of several ends at the right edge.
                        let x = if i > 0 && i + 1 == cells.len() {
                            pad_x + width - self.cell_width(cell)
                        } else {
                            pad_x
                        };
                        let right = x + self.value_width(cell);
                        self.cell(&mut pixmap, cell, right, baseline);
                    }
                }
                Line::Values { label, cells } => {
                    let baseline = (top + height / 2.0 + size * 0.355).round();
                    self.text(&mut pixmap, label, pad_x, baseline);
                    let mut right = pad_x + label_column;
                    for (cell, column) in cells.iter().zip(&columns) {
                        right += column;
                        self.cell(&mut pixmap, cell, right, baseline);
                    }
                }
            }
        }
        Rendered {
            pixmap,
            rows: extents,
        }
    }

    /// Every group side by side, divided by 1 px lines, on as many rows as
    /// the room asks for.
    fn bar(
        &mut self,
        config: &Config,
        data: &Data,
        lines: Vec<Option<Line>>,
        size: f32,
        scale: f32,
        room: Option<f32>,
    ) -> Rendered {
        let style = &config.style;
        let pad = (size * 0.75).round();
        // Between neighbours in a group, and on each side of a divider.
        let (inner, outer) = ((size * 0.7).round(), (size * 0.75).round());
        let rule = scale.max(1.0).round();
        let row_height = (size * 2.0).round();

        let mut segments = Vec::new();
        for line in lines.into_iter().flatten() {
            let (label, mut cells) = match line {
                Line::Graph => (None, Vec::new()),
                Line::Head(cells) => (None, cells),
                Line::Values { label, cells } => (Some(label), cells),
            };
            for cell in &mut cells {
                // A large number does not fit the bar's height, and room for
                // four digits keeps it still.
                if cell.value.medium {
                    cell.value.size = (size * 1.35).round();
                    cell.template = "8888";
                }
                if cell.template == "88.8" {
                    cell.template = "888.8";
                }
            }
            let width = if cells.is_empty() {
                (size * 6.0).round()
            } else {
                let mut width: f32 = cells.iter().map(|c| self.cell_width(c)).sum();
                width += inner * (cells.len() - 1) as f32;
                if let Some(label) = &label {
                    width += self.text_width(label) + (size * 0.5).round();
                }
                width.ceil()
            };
            segments.push(Segment {
                label,
                cells,
                width,
            });
        }

        let limit = room.map_or(f32::MAX, |r| r - 2.0 * pad);
        let mut rows: Vec<(f32, Vec<Segment>)> = Vec::new();
        for segment in segments {
            let step = 2.0 * outer + rule + segment.width;
            match rows.last_mut() {
                Some((width, row)) if *width + step <= limit => {
                    *width += step;
                    row.push(segment);
                }
                _ => rows.push((segment.width, vec![segment])),
            }
        }

        let widest = rows.iter().map(|r| r.0).fold(0.0, f32::max);
        let width = (widest + 2.0 * pad).ceil().max(1.0) as u32;
        let height = (rows.len() as f32 * row_height) as u32;
        let mut pixmap = Pixmap::new(width, height.max(1)).expect("overlay has a non-zero size");
        let extents = (0..rows.len())
            .map(|i| Some((i as f32 * row_height, row_height)))
            .collect();
        if rows.is_empty() {
            return Rendered {
                pixmap,
                rows: extents,
            };
        }
        background(&mut pixmap, style, style.radius * scale);

        let dim = mix(
            parse_color(&style.text),
            parse_color(&style.background),
            0.16,
        );
        let mut paint = Paint::default();
        paint.set_color(dim);
        for (i, (_, row)) in rows.iter().enumerate() {
            let top = i as f32 * row_height;
            let baseline = (top + row_height / 2.0 + size * 0.355).round();
            let mut x = pad;
            for (n, segment) in row.iter().enumerate() {
                if n > 0 {
                    x += outer;
                    let line = (x, top + size * 0.5, rule, row_height - size);
                    if let Some(rect) = tiny_skia::Rect::from_xywh(line.0, line.1, line.2, line.3) {
                        pixmap.fill_rect(rect, &paint, Transform::identity(), None);
                    }
                    x += rule + outer;
                }
                let mut at = x;
                if segment.cells.is_empty() {
                    let area = (x, top + size * 0.45, segment.width, row_height - size * 0.9);
                    graph(
                        &mut pixmap,
                        &data.intervals_ms,
                        style,
                        &config.graph,
                        area,
                        size,
                    );
                }
                if let Some(label) = &segment.label {
                    self.text(&mut pixmap, label, at.round(), baseline);
                    at += self.text_width(label) + (size * 0.5).round();
                }
                for cell in &segment.cells {
                    let right = (at + self.value_width(cell)).round();
                    self.cell(&mut pixmap, cell, right, baseline);
                    at += self.cell_width(cell) + inner;
                }
                x += segment.width;
            }
        }
        Rendered {
            pixmap,
            rows: extents,
        }
    }

    /// Installed fonts are only scanned if a font outside the bundle is asked for.
    fn use_family(&mut self, family: &str) {
        let known = |fonts: &FontSystem| {
            fonts
                .db()
                .faces()
                .any(|f| f.families.iter().any(|(name, _)| name == family))
        };
        if !known(&self.fonts) && !self.system_fonts {
            self.fonts.db_mut().load_system_fonts();
            self.system_fonts = true;
        }
        let family = if known(&self.fonts) {
            family
        } else {
            crate::config::DEFAULT_FONT
        };
        family.clone_into(&mut self.family);
    }

    /// Draw a cell whose value ends at `right`.
    fn cell(&mut self, pixmap: &mut Pixmap, cell: &Cell, right: f32, baseline: f32) {
        let x = right - self.text_width(&cell.value);
        self.text(pixmap, &cell.value, x.round(), baseline);
        if let Some(unit) = &cell.unit {
            self.text(pixmap, unit, (right + cell.gap).round(), baseline);
        }
    }

    fn shape(&mut self, span: &Span, text: &str) -> Buffer {
        let size = span.size;
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(size, size * 1.2));
        let weight = if span.medium {
            Weight::MEDIUM
        } else {
            Weight::NORMAL
        };
        let mut features = FontFeatures::new();
        features.enable(FeatureTag::new(b"tnum"));
        let attrs = Attrs::new()
            .family(Family::Name(&self.family))
            .weight(weight)
            .letter_spacing(span.spacing)
            .font_features(features);
        buffer.set_size(None, None);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.fonts, false);
        buffer
    }

    fn measure(&mut self, span: &Span, text: &str) -> f32 {
        self.shape(span, text)
            .layout_runs()
            .map(|r| r.line_w)
            .fold(0.0, f32::max)
    }

    fn text_width(&mut self, span: &Span) -> f32 {
        self.measure(span, &span.text)
    }

    /// The space kept for the value.
    fn value_width(&mut self, cell: &Cell) -> f32 {
        let actual = self.text_width(&cell.value);
        actual.max(self.measure(&cell.value, cell.template))
    }

    fn cell_width(&mut self, cell: &Cell) -> f32 {
        let unit = cell.unit.as_ref().map_or(0.0, |u| self.text_width(u));
        self.value_width(cell) + cell.gap + unit
    }

    /// Draw a span with its baseline at `baseline`; returns its advance.
    fn text(&mut self, pixmap: &mut Pixmap, span: &Span, x: f32, baseline: f32) {
        let mut buffer = self.shape(span, &span.text);
        let Some(line_y) = buffer.layout_runs().next().map(|r| r.line_y) else {
            return;
        };
        let (ox, oy) = (x as i32, (baseline - line_y).round() as i32);
        let c = span.color.to_color_u8();
        let color = cosmic_text::Color::rgb(c.red(), c.green(), c.blue());
        let (width, height) = (pixmap.width() as i32, pixmap.height() as i32);
        let pixels = pixmap.pixels_mut();
        buffer.draw(
            &mut self.fonts,
            &mut self.cache,
            color,
            |px, py, w, h, c| {
                for y in (oy + py)..(oy + py + h as i32) {
                    for x in (ox + px)..(ox + px + w as i32) {
                        if x >= 0 && y >= 0 && x < width && y < height {
                            let i = (y * width + x) as usize;
                            pixels[i] = blend(pixels[i], c);
                        }
                    }
                }
            },
        );
    }
}

/// Source-over of a straight-alpha glyph pixel onto a premultiplied one.
fn blend(dst: PremultipliedColorU8, src: cosmic_text::Color) -> PremultipliedColorU8 {
    let a = u32::from(src.a());
    let mix = |s: u8, d: u8| ((u32::from(s) * a + u32::from(d) * (255 - a) + 127) / 255) as u8;
    let alpha = mix(255, dst.alpha());
    PremultipliedColorU8::from_rgba(
        mix(src.r(), dst.red()).min(alpha),
        mix(src.g(), dst.green()).min(alpha),
        mix(src.b(), dst.blue()).min(alpha),
        alpha,
    )
    .unwrap_or(dst)
}

/// `#RRGGBB`; anything else is white.
pub fn parse_color(hex: &str) -> Color {
    let value = hex
        .strip_prefix('#')
        .filter(|h| h.len() == 6)
        .and_then(|h| u32::from_str_radix(h, 16).ok())
        .unwrap_or(0xff_ffff);
    Color::from_rgba8((value >> 16) as u8, (value >> 8) as u8, value as u8, 255)
}

fn fps_color(style: &Style, fps: f64) -> Color {
    // Half a frame of slack: a 60 FPS cap reads 59.9.
    let fps = fps + 0.5;
    parse_color(if fps < style.bad_below {
        &style.bad_color
    } else if fps < style.warn_below {
        &style.warn_color
    } else {
        &style.text
    })
}

/// `amount` of `a` mixed into `b`, both opaque.
fn mix(a: Color, b: Color, amount: f32) -> Color {
    let m = |a: f32, b: f32| a * amount + b * (1.0 - amount);
    Color::from_rgba(
        m(a.red(), b.red()),
        m(a.green(), b.green()),
        m(a.blue(), b.blue()),
        1.0,
    )
    .unwrap_or(a)
}

/// `bare` is a number shown on its own, which then needs no unit.
fn line(row: &[Metric], data: &Data, style: &Style, size: f32, bare: bool) -> Option<Line> {
    use Metric::*;
    let text = parse_color(&style.text);
    let dim = mix(text, parse_color(&style.background), 0.62);
    let span = |content: String, color| Span {
        text: content,
        size,
        medium: false,
        spacing: 0.0,
        color,
    };
    let cell = |value: String, template| Cell {
        value: span(value, text),
        template,
        unit: None,
        gap: 0.0,
    };
    let s = &data.sensors;
    let fixed = |v: Option<f64>, digits: usize| v.map_or("–".into(), |v| format!("{v:.digits$}"));

    let first = *row.first()?;
    let cells: Vec<Cell> = row
        .iter()
        .filter_map(|&metric| match metric {
            Fps => {
                let fps = data.reading.map(|r| r.fps);
                Some(Cell {
                    value: Span {
                        size: (size * 2.1).round(),
                        medium: true,
                        spacing: -0.05,
                        color: fps.map_or(text, |f| fps_color(style, f)),
                        ..span(fixed(fps, 0), text)
                    },
                    template: "888",
                    unit: (!bare).then(|| span("FPS".into(), dim)),
                    gap: (0.35 * size).round(),
                })
            }
            Frametime => Some(Cell {
                unit: Some(span(" ms".into(), dim)),
                ..cell(fixed(data.reading.map(|r| r.frametime_ms), 1), "88.8")
            }),
            Low1 => Some(cell(fixed(data.reading.map(|r| r.low_1pct_fps), 0), "888")),
            AvgFps => Some(cell(fixed(data.average_fps, 0), "888")),
            Graph => None,
            GpuUsage => Some(cell(format!("{:.0}%", s.gpu_usage?), "100%")),
            GpuTemp => Some(cell(format!("{:.0}°", s.gpu_temp?), "188°")),
            GpuPower => Some(cell(format!("{:.0} W", s.gpu_power?), "888 W")),
            CpuUsage => Some(cell(format!("{:.0}%", s.cpu_usage?), "100%")),
            CpuTemp => Some(cell(format!("{:.0}°", s.cpu_temp?), "188°")),
            Vram => Some(cell(format!("{:.1} G", s.vram_gib?), "88.8 G")),
            Ram => Some(cell(format!("{:.1} G", s.ram_gib?), "88.8 G")),
        })
        .collect();
    let name = match first {
        Graph => return Some(Line::Graph),
        Fps | Frametime => return (!cells.is_empty()).then_some(Line::Head(cells)),
        Low1 => "1% ≈",
        AvgFps => "AVG",
        GpuUsage | GpuTemp | GpuPower => "GPU",
        CpuUsage | CpuTemp => "CPU",
        Vram => "VRAM",
        Ram => "RAM",
    };
    (!cells.is_empty()).then(|| Line::Values {
        label: span(name.into(), dim),
        cells,
    })
}

fn compare_line(compare: &Compare, style: &Style, size: f32) -> Line {
    let text = parse_color(&style.text);
    let dim = mix(text, parse_color(&style.background), 0.62);
    let span = |content: String, color| Span {
        text: content,
        size,
        medium: false,
        spacing: 0.0,
        color,
    };
    let texts = compare.texts();
    let age = compare.age.is_some().then(|| texts.len() - 1);
    let cells = texts
        .into_iter()
        .enumerate()
        .map(|(i, content)| {
            // Words get more room than numbers in columns need, and the age,
            // which does not change, needs no space kept for it.
            let few = compare.average.is_err() && i == 1;
            let (content, template) = if Some(i) == age {
                (format!("  {content}"), "")
            } else if few {
                (format!("  {content}"), "  10/10 s")
            } else {
                (content, if i == 0 { "8888" } else { "+888 %" })
            };
            Cell {
                value: span(content, if Some(i) == age { dim } else { text }),
                template,
                unit: None,
                gap: 0.0,
            }
        })
        .collect();
    Line::Values {
        label: span("AVG".into(), dim),
        cells,
    }
}

fn background(pixmap: &mut Pixmap, style: &Style, radius: f32) {
    let (w, h) = (pixmap.width() as f32, pixmap.height() as f32);
    let r = radius.clamp(0.0, w.min(h) / 2.0);
    // Distance of a cubic control point that approximates a quarter circle.
    let k = r * 0.447_715;
    let mut path = PathBuilder::new();
    path.move_to(r, 0.0);
    path.line_to(w - r, 0.0);
    path.cubic_to(w - k, 0.0, w, k, w, r);
    path.line_to(w, h - r);
    path.cubic_to(w, h - k, w - k, h, w - r, h);
    path.line_to(r, h);
    path.cubic_to(k, h, 0.0, h - k, 0.0, h - r);
    path.line_to(0.0, r);
    path.cubic_to(0.0, k, k, 0.0, r, 0.0);
    path.close();
    let mut color = parse_color(&style.background);
    color.set_alpha(style.opacity.clamp(0.0, 1.0));
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    if let Some(path) = path.finish() {
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

/// One bar per slice of the history, as high as the longest frame interval in
/// it; bars well above the median stand out. Unless a scale is set, three
/// times the median is full height, so a steady rate draws a low even row.
fn graph(
    pixmap: &mut Pixmap,
    intervals: &[f32],
    style: &Style,
    options: &Graph,
    (x, y, width, height): (f32, f32, f32, f32),
    size: f32,
) {
    if intervals.is_empty() {
        return;
    }
    let mut sorted = intervals.to_vec();
    sorted.sort_unstable_by(f32::total_cmp);
    let median = sorted[sorted.len() / 2];
    let full = if options.max_ms > 0.0 {
        options.max_ms
    } else {
        (median * 3.0).max(1.0)
    };
    let gap = (size / 7.5).round().max(1.0);
    let count = ((width + gap) / (size / 3.0).round().max(gap + 1.0)) as usize;
    let total: f32 = intervals.iter().sum();
    let span_ms = (options.span_ns() / 1_000_000) as f32;
    let mut columns = vec![0.0f32; count.max(1)];
    // The newest interval ends at the right edge; a partial history is right-aligned.
    let mut at = span_ms - total.min(span_ms);
    for &interval in intervals {
        let index = |t: f32| (t / span_ms * columns.len() as f32) as usize;
        let (start, end) = (index(at), index(at + interval));
        at += interval;
        for column in columns.iter_mut().take(end + 1).skip(start) {
            *column = column.max(interval);
        }
    }
    let text = parse_color(&style.text);
    let usual = mix(text, parse_color(&style.background), 0.36);
    let step = (width + gap) / columns.len() as f32;
    let mut paint = Paint::default();
    for (i, &value) in columns.iter().enumerate() {
        if value <= 0.0 {
            continue;
        }
        let bar = ((value / full).min(1.0) * height).round().max(1.0);
        let left = (x + i as f32 * step).round();
        let right = (x + (i + 1) as f32 * step).round() - gap;
        paint.set_color(if value > median * 1.5 { text } else { usual });
        if let Some(rect) = tiny_skia::Rect::from_ltrb(left, y + height - bar, right, y + height) {
            pixmap.fill_rect(rect, &paint, Transform::identity(), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Preset;
    use crate::sensors::Sample;

    fn data(fps: f64) -> Data {
        Data {
            reading: Some(Reading {
                fps,
                frametime_ms: 1000.0 / fps,
                low_1pct_fps: fps,
            }),
            ..Data::default()
        }
    }

    #[test]
    fn unavailable_metrics_hide_their_row() {
        let config = Config::default();
        let out = Renderer::new().render(&config, &data(144.0), 1.0, None);
        assert!(out.rows[0].is_some());
        assert_eq!(out.rows[1], None, "no GPU or CPU readings");
    }

    #[test]
    fn size_does_not_jump_with_the_number() {
        let mut renderer = Renderer::new();
        let config = Config {
            preset: Preset::Minimal,
            ..Config::default()
        };
        let a = renderer.render(&config, &data(9.0), 1.0, None).pixmap;
        let b = renderer.render(&config, &data(144.0), 1.0, None).pixmap;
        assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    }

    #[test]
    fn color_only_below_thresholds() {
        let style = Style::default();
        assert_eq!(fps_color(&style, 59.9), parse_color(&style.text));
        assert_eq!(fps_color(&style, 45.0), parse_color(&style.warn_color));
        assert_eq!(fps_color(&style, 20.0), parse_color(&style.bad_color));
    }

    #[test]
    fn the_change_is_signed() {
        assert_eq!(change(117.0, 100.0), "+17 %");
        assert_eq!(change(92.0, 100.0), "−8 %");
        assert_eq!(change(100.2, 100.0), "±0 %");
        let few = Compare {
            average: Err(4),
            baseline: Some(100.0),
            age: Some("2 h old".into()),
        };
        assert_eq!(few.texts(), ["–", "4/10 s", "2 h old"]);
    }

    #[test]
    fn a_bar_is_one_line_that_does_not_move_and_wraps_to_fit() {
        let mut renderer = Renderer::new();
        let config = Config {
            preset: Preset::Bar,
            ..Config::default()
        };
        let sample = |v: f32| Data {
            sensors: Sample {
                gpu_usage: Some(v),
                gpu_temp: Some(v),
                gpu_power: Some(v),
                vram_gib: Some(v / 10.0),
                cpu_usage: Some(v),
                cpu_temp: Some(v),
                ram_gib: Some(v / 10.0),
            },
            compare: Some(Compare {
                average: Ok(f64::from(v)),
                baseline: Some(50.0),
                age: None,
            }),
            ..data(f64::from(v))
        };
        let a = renderer.render(&config, &sample(7.0), 1.0, None);
        let b = renderer.render(&config, &sample(100.0), 1.0, None);
        assert_eq!(a.rows.len(), 1);
        assert_eq!(a.pixmap.width(), b.pixmap.width());
        let narrow = renderer.render(&config, &sample(100.0), 1.0, Some(500.0));
        assert!(narrow.rows.len() > 1);
        assert!(narrow.pixmap.width() <= 500);
    }

    #[test]
    fn numbers_do_not_move_the_full_overlay() {
        let mut renderer = Renderer::new();
        let mut config = Config {
            preset: Preset::Full,
            ..Config::default()
        };
        for font in ["Geist Mono", "Geist", "Inter", "IBM Plex Sans Condensed"] {
            config.style.font = font.into();
            let sample = |v: f32| Data {
                sensors: Sample {
                    gpu_usage: Some(v),
                    gpu_temp: Some(v),
                    gpu_power: Some(v),
                    vram_gib: Some(v / 10.0),
                    cpu_usage: Some(v),
                    cpu_temp: Some(v),
                    ram_gib: Some(v / 10.0),
                },
                ..data(f64::from(v))
            };
            let a = renderer.render(&config, &sample(7.0), 1.0, None).pixmap;
            let b = renderer.render(&config, &sample(100.0), 1.0, None).pixmap;
            assert_eq!((a.width(), a.height()), (b.width(), b.height()), "{font}");
        }
    }
}
