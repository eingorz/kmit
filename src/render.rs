//! Draws the overlay. The settings preview uses the same code.

use cosmic_text::{
    Attrs, Buffer, Family, FeatureTag, FontFeatures, FontSystem, Metrics, Shaping, SwashCache,
    Weight, fontdb,
};
use tiny_skia::{
    Color, FillRule, Paint, PathBuilder, Pixmap, PremultipliedColorU8, Stroke, Transform,
};

use crate::config::{Config, Graph, Metric, Style};
use crate::sensors::Sample;
use crate::stats::Reading;

const FONTS: [&[u8]; 3] = [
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
}

pub struct Rendered {
    pub pixmap: Pixmap,
    /// Vertical extent (top, height) of each configured row; `None` if hidden.
    pub rows: Vec<Option<(f32, f32)>>,
}

struct Span {
    text: String,
    /// Widest expected text, so the layout does not jump as numbers change.
    template: &'static str,
    size: f32,
    medium: bool,
    color: Color,
}

/// Spans that stay together, e.g. `GPU 87%`.
struct Cell(Vec<Span>);

enum Line {
    /// Spread from edge to edge: the FPS row.
    Headline(Vec<Cell>),
    /// Aligned in columns shared with the other such rows.
    Columns(Vec<Cell>),
    Graph,
}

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

    pub fn render(&mut self, config: &Config, data: &Data, scale: f32) -> Rendered {
        let style = &config.style;
        self.use_family(&style.font);
        let size = style.size.clamp(8.0, 64.0) * scale;
        let rows = config.active_rows();
        let bare = rows.concat() == [Metric::Fps];
        let lines: Vec<Option<Line>> = rows
            .iter()
            .map(|row| line(row, data, style, size, bare))
            .collect();

        let pad_x = (size * 0.75).round();
        let pad_y = (size * 0.45).round();
        let gap = (size * 0.2).round();
        let cell_gap = size;
        let graph_height = (size * config.graph.height.clamp(1.0, 6.0)).round();

        let mut columns: Vec<f32> = Vec::new();
        for line in lines.iter().flatten() {
            if let Line::Columns(cells) = line {
                for (i, cell) in cells.iter().enumerate() {
                    let w = self.cell_width(cell, true);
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
        for line in &lines {
            let h = match line {
                None => {
                    extents.push(None);
                    continue;
                }
                Some(Line::Graph) => {
                    width = width.max(size * 11.0);
                    graph_height
                }
                Some(Line::Headline(cells)) => {
                    let w: f32 = cells.iter().map(|c| self.cell_width(c, true)).sum();
                    width = width.max(w + cell_gap * (cells.len() as f32 - 1.0));
                    line_height(cells)
                }
                Some(Line::Columns(cells)) => {
                    let used = &columns[..cells.len()];
                    let w: f32 = used.iter().sum();
                    width = width.max(w + cell_gap * (cells.len() as f32 - 1.0));
                    line_height(cells)
                }
            };
            if height > 0.0 {
                height += gap;
            }
            extents.push(Some((pad_y + height, h)));
            height += h;
        }

        let empty = height == 0.0;
        let w = (width + pad_x * 2.0).ceil().max(1.0) as u32;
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

        for (line, extent) in lines.iter().zip(&extents) {
            let (Some(line), Some((top, line_height))) = (line, extent) else {
                continue;
            };
            match line {
                Line::Graph => {
                    let color = parse_color(&style.text);
                    graph(
                        &mut pixmap,
                        &data.intervals_ms,
                        color,
                        &config.graph,
                        (pad_x, *top, width, *line_height),
                        scale,
                    );
                }
                Line::Headline(cells) => {
                    let widths: Vec<f32> =
                        cells.iter().map(|c| self.cell_width(c, false)).collect();
                    let spare = width - widths.iter().sum::<f32>();
                    let between = spare / (cells.len().max(2) - 1) as f32;
                    let baseline = top + line_height * 0.8;
                    let mut x = pad_x;
                    for (cell, cell_width) in cells.iter().zip(widths) {
                        self.cell(&mut pixmap, cell, x, baseline);
                        x += cell_width + between;
                    }
                }
                Line::Columns(cells) => {
                    let baseline = top + line_height * 0.8;
                    let mut x = pad_x;
                    for (cell, column) in cells.iter().zip(&columns) {
                        self.cell(&mut pixmap, cell, x, baseline);
                        x += column + cell_gap;
                    }
                }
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

    fn cell(&mut self, pixmap: &mut Pixmap, cell: &Cell, x: f32, baseline: f32) {
        let mut at = x;
        for span in &cell.0 {
            at += self.text(pixmap, span, at.round(), baseline);
        }
    }

    fn shape(&mut self, text: &str, size: f32, medium: bool) -> Buffer {
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(size, size * 1.2));
        let weight = if medium {
            Weight::MEDIUM
        } else {
            Weight::NORMAL
        };
        let mut features = FontFeatures::new();
        features.enable(FeatureTag::new(b"tnum"));
        let attrs = Attrs::new()
            .family(Family::Name(&self.family))
            .weight(weight)
            .font_features(features);
        buffer.set_size(None, None);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.fonts, false);
        buffer
    }

    fn text_width(&mut self, text: &str, size: f32, medium: bool) -> f32 {
        self.shape(text, size, medium)
            .layout_runs()
            .map(|r| r.line_w)
            .fold(0.0, f32::max)
    }

    fn cell_width(&mut self, cell: &Cell, stable: bool) -> f32 {
        cell.0
            .iter()
            .map(|s| {
                let actual = self.text_width(&s.text, s.size, s.medium);
                if stable {
                    actual.max(self.text_width(s.template, s.size, s.medium))
                } else {
                    actual
                }
            })
            .sum()
    }

    /// Draw a span with its baseline at `baseline`; returns its advance.
    fn text(&mut self, pixmap: &mut Pixmap, span: &Span, x: f32, baseline: f32) -> f32 {
        let mut buffer = self.shape(&span.text, span.size, span.medium);
        let Some((line_y, advance)) = buffer.layout_runs().next().map(|r| (r.line_y, r.line_w))
        else {
            return 0.0;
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
        advance
    }
}

fn line_height(cells: &[Cell]) -> f32 {
    cells
        .iter()
        .flat_map(|c| &c.0)
        .map(|s| (s.size * 1.2).round())
        .fold(0.0, f32::max)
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

fn line(row: &[Metric], data: &Data, style: &Style, size: f32, bare: bool) -> Option<Line> {
    if row.contains(&Metric::Graph) {
        return Some(Line::Graph);
    }
    let cells: Vec<Cell> = row
        .iter()
        .enumerate()
        .filter_map(|(i, &metric)| {
            // "GPU" / "CPU" is written once, before the first of its values.
            let first = |family: &[Metric]| !row[..i].iter().any(|m| family.contains(m));
            cell(metric, data, style, size, bare, &first)
        })
        .collect();
    let headline = row
        .iter()
        .any(|m| matches!(m, Metric::Fps | Metric::Frametime));
    (!cells.is_empty()).then_some(if headline {
        Line::Headline(cells)
    } else {
        Line::Columns(cells)
    })
}

fn cell(
    metric: Metric,
    data: &Data,
    style: &Style,
    size: f32,
    bare: bool,
    first: &dyn Fn(&[Metric]) -> bool,
) -> Option<Cell> {
    use Metric::*;
    let text = parse_color(&style.text);
    let dim = Color::from_rgba(text.red(), text.green(), text.blue(), 0.6).unwrap_or(text);
    let span = |text_: String, template, color| Span {
        text: text_,
        template,
        size,
        medium: false,
        color,
    };
    let label = |name: &str| span(format!("{name} "), "", dim);
    let value = |v: String, template| span(v, template, text);
    let s = &data.sensors;

    let spans = match metric {
        Fps => {
            let fps = data.reading.map(|r| r.fps);
            let mut spans = vec![Span {
                text: fps.map_or("–".into(), |f| format!("{f:.0}")),
                template: "888",
                size: (size * if bare { 2.0 } else { 1.6 }).round(),
                medium: true,
                color: fps.map_or(text, |f| fps_color(style, f)),
            }];
            if !bare {
                spans.push(span(" FPS".into(), "", dim));
            }
            spans
        }
        Frametime => vec![
            value(
                data.reading
                    .map_or("–".into(), |r| format!("{:.1}", r.frametime_ms)),
                "88.8",
            ),
            span(" ms".into(), "", dim),
        ],
        Low1 => vec![
            label("1% low ≈"),
            value(
                data.reading
                    .map_or("–".into(), |r| format!("{:.0}", r.low_1pct_fps)),
                "888",
            ),
        ],
        AvgFps => vec![
            label("avg"),
            value(
                data.average_fps.map_or("–".into(), |f| format!("{f:.0}")),
                "888",
            ),
        ],
        Graph => return None,
        GpuUsage => vec![label("GPU"), value(format!("{:.0}%", s.gpu_usage?), "100%")],
        GpuTemp | GpuPower | CpuTemp => {
            let (v, family, name): (String, &[Metric], &str) = match metric {
                GpuTemp => (
                    format!("{:.0}°C", s.gpu_temp?),
                    &[GpuUsage, GpuTemp, GpuPower],
                    "GPU",
                ),
                GpuPower => (
                    format!("{:.0} W", s.gpu_power?),
                    &[GpuUsage, GpuTemp, GpuPower],
                    "GPU",
                ),
                _ => (format!("{:.0}°C", s.cpu_temp?), &[CpuUsage, CpuTemp], "CPU"),
            };
            let mut spans = Vec::new();
            if first(family) {
                spans.push(label(name));
            }
            spans.push(value(v, if metric == GpuPower { "888 W" } else { "88°C" }));
            spans
        }
        CpuUsage => vec![label("CPU"), value(format!("{:.0}%", s.cpu_usage?), "100%")],
        Vram => vec![label("VRAM"), value(format!("{:.1}", s.vram_gib?), "88.8")],
        Ram => vec![label("RAM"), value(format!("{:.1}", s.ram_gib?), "88.8")],
    };
    Some(Cell(spans))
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

/// A sparkline with one point per column, the longest interval in it. Unless a
/// scale is set, three times the median is full height, so a steady rate draws
/// a low flat line.
fn graph(
    pixmap: &mut Pixmap,
    intervals: &[f32],
    color: Color,
    options: &Graph,
    (x, y, width, height): (f32, f32, f32, f32),
    scale: f32,
) {
    if intervals.is_empty() {
        return;
    }
    let mut sorted = intervals.to_vec();
    sorted.sort_unstable_by(f32::total_cmp);
    let full = if options.max_ms > 0.0 {
        options.max_ms
    } else {
        (sorted[sorted.len() / 2] * 3.0).max(1.0)
    };
    let step = (2.0 * scale).max(1.0);
    let total: f32 = intervals.iter().sum();
    let span_ms = (options.span_ns() / 1_000_000) as f32;
    let mut columns = vec![0.0f32; (width / step) as usize];
    // The newest interval ends at the right edge; a partial history is right-aligned.
    let mut at = span_ms - total.min(span_ms);
    for &interval in intervals {
        let start = (at / span_ms * columns.len() as f32) as usize;
        at += interval;
        let end = (at / span_ms * columns.len() as f32) as usize;
        for column in columns.iter_mut().take(end + 1).skip(start) {
            *column = column.max(interval);
        }
    }
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    let mut path = PathBuilder::new();
    let mut drawing = false;
    for (i, &value) in columns.iter().enumerate() {
        if value <= 0.0 {
            drawing = false;
            continue;
        }
        let px = x + (i as f32 + 0.5) * step;
        let py = y + height - (value / full).min(1.0) * (height - scale) - scale / 2.0;
        if std::mem::replace(&mut drawing, true) {
            path.line_to(px, py);
        } else {
            path.move_to(px, py);
        }
    }
    let stroke = Stroke {
        width: (1.25 * scale).max(1.0),
        ..Stroke::default()
    };
    if let Some(path) = path.finish() {
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Preset;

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
        let out = Renderer::new().render(&config, &data(144.0), 1.0);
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
        let a = renderer.render(&config, &data(9.0), 1.0).pixmap;
        let b = renderer.render(&config, &data(144.0), 1.0).pixmap;
        assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    }

    #[test]
    fn color_only_below_thresholds() {
        let style = Style::default();
        assert_eq!(fps_color(&style, 59.9), parse_color(&style.text));
        assert_eq!(fps_color(&style, 45.0), parse_color(&style.warn_color));
        assert_eq!(fps_color(&style, 20.0), parse_color(&style.bad_color));
    }
}
