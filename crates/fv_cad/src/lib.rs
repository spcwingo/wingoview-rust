use dxf::entities::*;
use dxf::enums::{
    AttachmentPoint, BackgroundFillSetting, DrawingDirection, HorizontalTextJustification,
    VerticalTextJustification,
};
use dxf::{Drawing, LwPolylineVertex, Point, Vector};
use egui::epaint::AlphaFromCoverage;
use egui::text::{Fonts, LayoutJob, TextFormat};
use egui::{FontFamily, FontId};
use fv_core::{Error, Image, Result};
use fv_paint::{Brush, TextStyle, draw_ellipse, draw_line, draw_text};
use fv_plugin_api::{Codec, DecodeOptions};
use std::f64::consts::{PI, TAU};
use std::io::Cursor;

pub struct CadCodec;

impl Codec for CadCodec {
    fn name(&self) -> &'static str {
        "DXF CAD"
    }

    fn formats(&self) -> &'static str {
        "DXF"
    }

    fn decode(&self, input: &[u8], options: &DecodeOptions) -> Result<Image> {
        if options.page != 0 {
            return Err(Error::Unsupported("DXF contains one drawing".into()));
        }
        let drawing = Drawing::load(&mut Cursor::new(input))
            .map_err(|error| Error::Decode(error.to_string()))?;
        render_drawing(&drawing, 1024, 768)
    }
}

#[derive(Clone, Copy)]
struct Transform {
    center_x: f64,
    center_y: f64,
    scale: f64,
    width: u32,
    height: u32,
}

impl Transform {
    fn map(self, point: &Point) -> (i32, i32) {
        (
            (self.width as f64 / 2.0 + (point.x - self.center_x) * self.scale).round() as i32,
            (self.height as f64 / 2.0 - (point.y - self.center_y) * self.scale).round() as i32,
        )
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
    initialized: bool,
}

impl Bounds {
    fn new() -> Self {
        Self {
            min_x: 0.0,
            min_y: 0.0,
            max_x: 0.0,
            max_y: 0.0,
            initialized: false,
        }
    }

    fn include(&mut self, point: &Point) -> Result<()> {
        if !point.x.is_finite() || !point.y.is_finite() {
            return Err(Error::Decode("non-finite DXF coordinate".into()));
        }
        if self.initialized {
            self.min_x = self.min_x.min(point.x);
            self.min_y = self.min_y.min(point.y);
            self.max_x = self.max_x.max(point.x);
            self.max_y = self.max_y.max(point.y);
        } else {
            self.min_x = point.x;
            self.min_y = point.y;
            self.max_x = point.x;
            self.max_y = point.y;
            self.initialized = true;
        }
        Ok(())
    }
}

struct EllipticalArc {
    center: Point,
    major: Vector,
    minor: Vector,
    start: f64,
    sweep: f64,
}

impl EllipticalArc {
    fn new(ellipse: &Ellipse) -> Result<Self> {
        let major = &ellipse.major_axis;
        let normal = &ellipse.normal;
        if !ellipse.center.x.is_finite()
            || !ellipse.center.y.is_finite()
            || !ellipse.center.z.is_finite()
            || ![major.x, major.y, major.z, normal.x, normal.y, normal.z]
                .into_iter()
                .all(f64::is_finite)
        {
            return Err(Error::Decode("non-finite DXF ellipse geometry".into()));
        }
        let major_length = (major.x * major.x + major.y * major.y + major.z * major.z).sqrt();
        let normal_length =
            (normal.x * normal.x + normal.y * normal.y + normal.z * normal.z).sqrt();
        if major_length == 0.0 || !major_length.is_finite() {
            return Err(Error::Decode("invalid DXF ellipse major axis".into()));
        }
        if normal_length == 0.0 || !normal_length.is_finite() {
            return Err(Error::Decode("invalid DXF ellipse normal".into()));
        }
        if !ellipse.minor_axis_ratio.is_finite() || ellipse.minor_axis_ratio <= 0.0 {
            return Err(Error::Decode("invalid DXF ellipse axis ratio".into()));
        }
        let ratio = ellipse.minor_axis_ratio / normal_length;
        let minor = Vector::new(
            (normal.y * major.z - normal.z * major.y) * ratio,
            (normal.z * major.x - normal.x * major.z) * ratio,
            (normal.x * major.y - normal.y * major.x) * ratio,
        );
        Ok(Self {
            center: ellipse.center.clone(),
            major: major.clone(),
            minor,
            start: ellipse.start_parameter,
            sweep: angular_sweep(ellipse.start_parameter, ellipse.end_parameter)?,
        })
    }

    fn point(&self, parameter: f64) -> Point {
        let cosine = parameter.cos();
        let sine = parameter.sin();
        Point::new(
            self.center.x + self.major.x * cosine + self.minor.x * sine,
            self.center.y + self.major.y * cosine + self.minor.y * sine,
            self.center.z + self.major.z * cosine + self.minor.z * sine,
        )
    }

    fn extrema_parameters(&self) -> [f64; 4] {
        let x = self.minor.x.atan2(self.major.x);
        let y = self.minor.y.atan2(self.major.y);
        [x, x + PI, y, y + PI]
    }

    fn points(&self) -> Vec<Point> {
        let steps = ((self.sweep / (5.0 * PI / 180.0)).ceil() as usize).max(1);
        let mut parameters = (0..=steps)
            .map(|index| self.start + self.sweep * index as f64 / steps as f64)
            .collect::<Vec<_>>();
        parameters.extend(
            self.extrema_parameters()
                .into_iter()
                .map(|parameter| self.start + (parameter - self.start).rem_euclid(TAU))
                .filter(|parameter| *parameter <= self.start + self.sweep),
        );
        parameters.sort_by(f64::total_cmp);
        parameters.dedup_by(|left, right| *left == *right);
        parameters
            .into_iter()
            .map(|parameter| self.point(parameter))
            .collect()
    }
}

struct TextMetrics {
    width: f64,
    height: f64,
    baseline: f64,
}

struct PositionedText {
    text: String,
    top_left: Point,
    width: f64,
    height: f64,
    font_height: f64,
}

enum Geometry<'a> {
    Line(&'a Line),
    Circle(&'a Circle),
    Arc(&'a Arc),
    LwPolyline(&'a LwPolyline),
    Polyline(&'a Polyline),
    Ellipse(EllipticalArc),
    FilledFace([Point; 4]),
    Point(&'a Point),
    Text(PositionedText),
}

struct PreparedEntity<'a> {
    geometry: Geometry<'a>,
    brush: Brush,
}

fn prepare_entity(entity: &Entity) -> Result<Option<PreparedEntity<'_>>> {
    let geometry = match &entity.specific {
        EntityType::Line(line) => Geometry::Line(line),
        EntityType::Circle(circle) => Geometry::Circle(circle),
        EntityType::Arc(arc) => Geometry::Arc(arc),
        EntityType::LwPolyline(polyline) => Geometry::LwPolyline(polyline),
        EntityType::Polyline(polyline) => Geometry::Polyline(polyline),
        EntityType::Ellipse(ellipse) => Geometry::Ellipse(EllipticalArc::new(ellipse)?),
        EntityType::Solid(solid) => Geometry::FilledFace([
            solid.first_corner.clone(),
            solid.second_corner.clone(),
            solid.fourth_corner.clone(),
            solid.third_corner.clone(),
        ]),
        EntityType::Trace(trace) => Geometry::FilledFace([
            trace.first_corner.clone(),
            trace.second_corner.clone(),
            trace.fourth_corner.clone(),
            trace.third_corner.clone(),
        ]),
        EntityType::Face3D(face) => Geometry::FilledFace([
            face.first_corner.clone(),
            face.second_corner.clone(),
            face.third_corner.clone(),
            face.fourth_corner.clone(),
        ]),
        EntityType::ModelPoint(point) => Geometry::Point(&point.location),
        EntityType::Text(text) => {
            let Some(text) = position_text(text)? else {
                return Ok(None);
            };
            Geometry::Text(text)
        }
        EntityType::MText(text) => {
            let Some(text) = position_mtext(text)? else {
                return Ok(None);
            };
            Geometry::Text(text)
        }
        _ => return Ok(None),
    };
    Ok(Some(PreparedEntity {
        geometry,
        brush: Brush {
            color: entity_color(entity.common.color.index()),
            size: 1,
        },
    }))
}

fn prepare_entities(drawing: &Drawing) -> Result<Vec<PreparedEntity<'_>>> {
    let mut prepared = Vec::new();
    for entity in drawing.entities() {
        if let Some(entity) = prepare_entity(entity)? {
            prepared.push(entity);
        }
    }
    Ok(prepared)
}

fn prepared_bounds(prepared: &[PreparedEntity<'_>]) -> Result<Bounds> {
    let mut bounds = Bounds::new();
    for entity in prepared {
        match &entity.geometry {
            Geometry::Line(line) => {
                bounds.include(&line.p1)?;
                bounds.include(&line.p2)?;
            }
            Geometry::Circle(circle) => {
                include_circle(&mut bounds, &circle.center, circle.radius)?;
            }
            Geometry::Arc(arc) => include_arc(&mut bounds, arc)?,
            Geometry::LwPolyline(polyline) => {
                for (index, vertex) in polyline.vertices.iter().enumerate() {
                    bounds.include(&Point::new(vertex.x, vertex.y, 0.0))?;
                    let next = polyline.vertices.get(index + 1).or_else(|| {
                        (polyline.flags & 1 != 0 && polyline.vertices.len() > 2)
                            .then(|| &polyline.vertices[0])
                    });
                    if vertex.bulge != 0.0
                        && let Some(next) = next
                    {
                        include_arc(&mut bounds, &bulge_arc(vertex, next)?)?;
                    }
                }
            }
            Geometry::Polyline(polyline) => {
                for vertex in polyline.vertices() {
                    bounds.include(&vertex.location)?;
                }
            }
            Geometry::Ellipse(ellipse) => include_ellipse(&mut bounds, ellipse)?,
            Geometry::FilledFace(corners) => {
                for corner in corners {
                    bounds.include(corner)?;
                }
            }
            Geometry::Point(point) => bounds.include(point)?,
            Geometry::Text(text) => {
                bounds.include(&text.top_left)?;
                bounds.include(&Point::new(
                    text.top_left.x + text.width,
                    text.top_left.y - text.height,
                    text.top_left.z,
                ))?;
            }
        }
    }
    Ok(bounds)
}

fn render_drawing(drawing: &Drawing, width: u32, height: u32) -> Result<Image> {
    let prepared = prepare_entities(drawing)?;
    let bounds = prepared_bounds(&prepared)?;
    if prepared.is_empty() || !bounds.initialized {
        return Err(Error::Unsupported(
            "DXF contains no supported line, polyline, circle, arc, ellipse, filled face, point, or text entities"
                .into(),
        ));
    }
    let span_x = (bounds.max_x - bounds.min_x).max(1e-9);
    let span_y = (bounds.max_y - bounds.min_y).max(1e-9);
    let scale = ((width as f64 - 20.0) / span_x)
        .min((height as f64 - 20.0) / span_y)
        .max(1e-9);
    let transform = Transform {
        center_x: (bounds.min_x + bounds.max_x) / 2.0,
        center_y: (bounds.min_y + bounds.max_y) / 2.0,
        scale,
        width,
        height,
    };
    let mut image = Image::solid(width, height, [255, 255, 255, 255])?;
    for entity in prepared {
        match entity.geometry {
            Geometry::Line(line) => draw_line(
                &mut image,
                transform.map(&line.p1),
                transform.map(&line.p2),
                entity.brush,
            )?,
            Geometry::Circle(circle) => draw_ellipse(
                &mut image,
                transform.map(&circle.center),
                (
                    (circle.radius * scale).round().max(1.0) as u32,
                    (circle.radius * scale).round().max(1.0) as u32,
                ),
                entity.brush,
            )?,
            Geometry::Arc(arc) => {
                for pair in arc_points(arc)?.windows(2) {
                    draw_line(
                        &mut image,
                        transform.map(&pair[0]),
                        transform.map(&pair[1]),
                        entity.brush,
                    )?;
                }
            }
            Geometry::LwPolyline(polyline) => {
                draw_lwpolyline(&mut image, polyline, transform, entity.brush)?;
            }
            Geometry::Polyline(polyline) => {
                let points = polyline
                    .vertices()
                    .map(|vertex| vertex.location.clone())
                    .collect::<Vec<_>>();
                draw_polyline(&mut image, &points, false, transform, entity.brush)?;
            }
            Geometry::Ellipse(ellipse) => {
                for pair in ellipse.points().windows(2) {
                    draw_line(
                        &mut image,
                        transform.map(&pair[0]),
                        transform.map(&pair[1]),
                        entity.brush,
                    )?;
                }
            }
            Geometry::FilledFace(corners) => {
                fill_face(&mut image, &corners, transform, entity.brush.color);
            }
            Geometry::Point(point) => draw_line(
                &mut image,
                transform.map(point),
                transform.map(point),
                Brush {
                    size: 3,
                    ..entity.brush
                },
            )?,
            Geometry::Text(text) => {
                let font_size = text.font_height * scale;
                if !(1.0..=512.0).contains(&font_size) {
                    return Err(Error::Unsupported(
                        "scaled DXF text size is outside the renderer's 1-512 pixel range".into(),
                    ));
                }
                draw_text(
                    &mut image,
                    transform.map(&text.top_left),
                    &text.text,
                    TextStyle {
                        size: font_size as f32,
                        color: entity.brush.color,
                        ..TextStyle::default()
                    },
                )?;
            }
        }
    }
    Ok(image)
}

fn angular_sweep(start: f64, end: f64) -> Result<f64> {
    if !start.is_finite() || !end.is_finite() {
        return Err(Error::Decode("non-finite DXF angle".into()));
    }
    let delta = end - start;
    if !delta.is_finite() {
        return Err(Error::Decode("invalid DXF angular range".into()));
    }
    if delta > 0.0 {
        return Ok(delta.min(TAU));
    }
    let wrapped = delta.rem_euclid(TAU);
    Ok(if wrapped == 0.0 { TAU } else { wrapped })
}

fn parameter_on_arc(parameter: f64, start: f64, sweep: f64) -> bool {
    sweep >= TAU || (parameter - start).rem_euclid(TAU) <= sweep
}

fn include_ellipse(bounds: &mut Bounds, ellipse: &EllipticalArc) -> Result<()> {
    bounds.include(&ellipse.point(ellipse.start))?;
    bounds.include(&ellipse.point(ellipse.start + ellipse.sweep))?;
    for parameter in ellipse.extrema_parameters() {
        if parameter_on_arc(parameter, ellipse.start, ellipse.sweep) {
            bounds.include(&ellipse.point(parameter))?;
        }
    }
    Ok(())
}

fn measure_text(text: &str, font_height: f64) -> Result<TextMetrics> {
    if !font_height.is_finite() || font_height <= 0.0 {
        return Err(Error::Decode("invalid DXF text height".into()));
    }
    const REFERENCE_SIZE: f32 = 64.0;
    let fonts = Fonts::new(
        1.0,
        2048,
        AlphaFromCoverage::Linear,
        egui::FontDefinitions::default(),
    );
    let format = TextFormat {
        font_id: FontId::new(REFERENCE_SIZE, FontFamily::Proportional),
        ..TextFormat::default()
    };
    let galley = fonts.layout_job(LayoutJob::simple_format(text.to_owned(), format));
    let factor = font_height / f64::from(REFERENCE_SIZE);
    let size = galley.size();
    let baseline = galley
        .rows
        .first()
        .and_then(|row| row.glyphs.first().map(|glyph| row.pos.y + glyph.pos.y))
        .unwrap_or(REFERENCE_SIZE * 0.8);
    let metrics = TextMetrics {
        width: f64::from(size.x) * factor,
        height: f64::from(size.y) * factor,
        baseline: f64::from(baseline) * factor,
    };
    if !metrics.width.is_finite() || !metrics.height.is_finite() || !metrics.baseline.is_finite() {
        return Err(Error::Decode("invalid DXF text dimensions".into()));
    }
    Ok(metrics)
}

fn position_text(text: &Text) -> Result<Option<PositionedText>> {
    if text.value.is_empty() {
        return Ok(None);
    }
    if text.value.contains(['\r', '\n']) {
        return Err(Error::Unsupported(
            "multiline DXF TEXT is unsupported".into(),
        ));
    }
    if text.rotation.rem_euclid(360.0) != 0.0
        || text.relative_x_scale_factor != 1.0
        || text.oblique_angle != 0.0
        || text.text_generation_flags != 0
        || text.normal.x != 0.0
        || text.normal.y != 0.0
        || text.normal.z <= 0.0
    {
        return Err(Error::Unsupported(
            "rotated, scaled, oblique, mirrored, or extruded DXF TEXT is unsupported".into(),
        ));
    }
    let metrics = measure_text(&text.value, text.text_height)?;
    let anchor = if text.horizontal_text_justification == HorizontalTextJustification::Left
        && text.vertical_text_justification == VerticalTextJustification::Baseline
    {
        &text.location
    } else {
        &text.second_alignment_point
    };
    let left = match text.horizontal_text_justification {
        HorizontalTextJustification::Left => anchor.x,
        HorizontalTextJustification::Center | HorizontalTextJustification::Middle => {
            anchor.x - metrics.width / 2.0
        }
        HorizontalTextJustification::Right => anchor.x - metrics.width,
        HorizontalTextJustification::Aligned | HorizontalTextJustification::Fit => {
            return Err(Error::Unsupported(
                "aligned or fitted DXF TEXT is unsupported".into(),
            ));
        }
    };
    let top = if text.horizontal_text_justification == HorizontalTextJustification::Middle
        || text.vertical_text_justification == VerticalTextJustification::Middle
    {
        anchor.y + metrics.height / 2.0
    } else {
        match text.vertical_text_justification {
            VerticalTextJustification::Baseline => anchor.y + metrics.baseline,
            VerticalTextJustification::Bottom => anchor.y + metrics.height,
            VerticalTextJustification::Top => anchor.y,
            VerticalTextJustification::Middle => unreachable!(),
        }
    };
    Ok(Some(PositionedText {
        text: text.value.clone(),
        top_left: Point::new(left, top, anchor.z),
        width: metrics.width,
        height: metrics.height,
        font_height: text.text_height,
    }))
}

fn position_mtext(text: &MText) -> Result<Option<PositionedText>> {
    let raw = text.extended_text.concat() + &text.text;
    if raw.is_empty() {
        return Ok(None);
    }
    if text.rotation_angle.rem_euclid(360.0) != 0.0
        || text.x_axis_direction.x <= 0.0
        || text.x_axis_direction.y != 0.0
        || text.x_axis_direction.z != 0.0
        || text.extrusion_direction.x != 0.0
        || text.extrusion_direction.y != 0.0
        || text.extrusion_direction.z <= 0.0
        || text.drawing_direction != DrawingDirection::LeftToRight
        || text.line_spacing_factor != 1.0
        || text.column_type != 0
        || text.column_count != 0
        || text.background_fill_setting != BackgroundFillSetting::Off
    {
        return Err(Error::Unsupported(
            "rotated, vertical, custom-spaced, columnar, background-filled, or extruded DXF MTEXT is unsupported"
                .into(),
        ));
    }
    let value = normalize_mtext(&raw)?;
    let metrics = measure_text(&value, text.initial_text_height)?;
    if text.reference_rectangle_width > 1.0 && metrics.width > text.reference_rectangle_width + 1e-9
    {
        return Err(Error::Unsupported(
            "DXF MTEXT requiring automatic line wrapping is unsupported".into(),
        ));
    }
    let left = match text.attachment_point {
        AttachmentPoint::TopLeft | AttachmentPoint::MiddleLeft | AttachmentPoint::BottomLeft => {
            text.insertion_point.x
        }
        AttachmentPoint::TopCenter
        | AttachmentPoint::MiddleCenter
        | AttachmentPoint::BottomCenter => text.insertion_point.x - metrics.width / 2.0,
        AttachmentPoint::TopRight | AttachmentPoint::MiddleRight | AttachmentPoint::BottomRight => {
            text.insertion_point.x - metrics.width
        }
    };
    let top = match text.attachment_point {
        AttachmentPoint::TopLeft | AttachmentPoint::TopCenter | AttachmentPoint::TopRight => {
            text.insertion_point.y
        }
        AttachmentPoint::MiddleLeft
        | AttachmentPoint::MiddleCenter
        | AttachmentPoint::MiddleRight => text.insertion_point.y + metrics.height / 2.0,
        AttachmentPoint::BottomLeft
        | AttachmentPoint::BottomCenter
        | AttachmentPoint::BottomRight => text.insertion_point.y + metrics.height,
    };
    Ok(Some(PositionedText {
        text: value,
        top_left: Point::new(left, top, text.insertion_point.z),
        width: metrics.width,
        height: metrics.height,
        font_height: text.initial_text_height,
    }))
}

fn normalize_mtext(raw: &str) -> Result<String> {
    let mut normalized = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\\' => match chars.next() {
                Some('P' | 'p') => normalized.push('\n'),
                Some('~') => normalized.push('\u{00a0}'),
                Some('\\') => normalized.push('\\'),
                Some('{') => normalized.push('{'),
                Some('}') => normalized.push('}'),
                Some(_) => {
                    return Err(Error::Unsupported(
                        "DXF MTEXT inline formatting is unsupported".into(),
                    ));
                }
                None => return Err(Error::Decode("unterminated DXF MTEXT escape".into())),
            },
            '{' | '}' => {
                return Err(Error::Unsupported(
                    "DXF MTEXT formatting groups are unsupported".into(),
                ));
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                normalized.push('\n');
            }
            _ => normalized.push(character),
        }
    }
    Ok(normalized)
}

fn fill_face(image: &mut Image, corners: &[Point; 4], transform: Transform, color: [u8; 4]) {
    let points: [(i32, i32); 4] = std::array::from_fn(|index| transform.map(&corners[index]));
    fill_triangle(image, [points[0], points[1], points[2]], color);
    fill_triangle(image, [points[0], points[2], points[3]], color);
}

fn fill_triangle(image: &mut Image, points: [(i32, i32); 3], color: [u8; 4]) {
    fn edge(start: (i32, i32), end: (i32, i32), point: (f64, f64)) -> f64 {
        (f64::from(end.0) - f64::from(start.0)) * (point.1 - f64::from(start.1))
            - (f64::from(end.1) - f64::from(start.1)) * (point.0 - f64::from(start.0))
    }

    let area = edge(
        points[0],
        points[1],
        (f64::from(points[2].0), f64::from(points[2].1)),
    );
    if area == 0.0 {
        return;
    }
    let left = points
        .iter()
        .map(|point| point.0)
        .min()
        .expect("three points")
        .clamp(0, image.width() as i32);
    let right = points
        .iter()
        .map(|point| point.0)
        .max()
        .expect("three points")
        .clamp(0, image.width() as i32);
    let top = points
        .iter()
        .map(|point| point.1)
        .min()
        .expect("three points")
        .clamp(0, image.height() as i32);
    let bottom = points
        .iter()
        .map(|point| point.1)
        .max()
        .expect("three points")
        .clamp(0, image.height() as i32);
    for y in top..bottom {
        for x in left..right {
            let point = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            let first = edge(points[1], points[2], point);
            let second = edge(points[2], points[0], point);
            let third = edge(points[0], points[1], point);
            if (first >= 0.0 && second >= 0.0 && third >= 0.0)
                || (first <= 0.0 && second <= 0.0 && third <= 0.0)
            {
                let index = (y as usize * image.width() as usize + x as usize) * 4;
                image.as_rgba_mut()[index..index + 4].copy_from_slice(&color);
            }
        }
    }
}

fn draw_lwpolyline(
    image: &mut Image,
    polyline: &LwPolyline,
    transform: Transform,
    brush: Brush,
) -> Result<()> {
    let closed = polyline.flags & 1 != 0 && polyline.vertices.len() > 2;
    for (index, start) in polyline.vertices.iter().enumerate() {
        let next = polyline
            .vertices
            .get(index + 1)
            .or_else(|| closed.then(|| &polyline.vertices[0]));
        let Some(end) = next else {
            continue;
        };
        if start.bulge != 0.0 {
            let arc = bulge_arc(start, end)?;
            for pair in arc_points(&arc)?.windows(2) {
                draw_line(
                    image,
                    transform.map(&pair[0]),
                    transform.map(&pair[1]),
                    brush,
                )?;
            }
        } else {
            let start = Point::new(start.x, start.y, 0.0);
            let end = Point::new(end.x, end.y, 0.0);
            draw_line(image, transform.map(&start), transform.map(&end), brush)?;
        }
    }
    Ok(())
}

fn bulge_arc(start: &LwPolylineVertex, end: &LwPolylineVertex) -> Result<Arc> {
    if !start.bulge.is_finite() || start.bulge == 0.0 {
        return Err(Error::Decode("invalid DXF polyline bulge".into()));
    }
    let (start_x, start_y, end_x, end_y, bulge) = if start.bulge < 0.0 {
        (end.x, end.y, start.x, start.y, -start.bulge)
    } else {
        (start.x, start.y, end.x, end.y, start.bulge)
    };
    let dx = end_x - start_x;
    let dy = end_y - start_y;
    let chord = dx.hypot(dy);
    if !chord.is_finite() || chord <= 0.0 {
        return Err(Error::Decode("DXF bulge segment has zero length".into()));
    }
    let midpoint_x = (start_x + end_x) / 2.0;
    let midpoint_y = (start_y + end_y) / 2.0;
    let half = chord / 2.0;
    let offset = half * (1.0 - bulge * bulge) / (2.0 * bulge);
    let center = Point::new(
        midpoint_x + dy / chord * offset,
        midpoint_y - dx / chord * offset,
        0.0,
    );
    let radius = half * (1.0 + bulge * bulge) / (2.0 * bulge);
    let start_angle = (start_y - center.y).atan2(start_x - center.x) * 180.0 / PI;
    let end_angle = (end_y - center.y).atan2(end_x - center.x) * 180.0 / PI;
    Ok(Arc::new(center, radius, start_angle, end_angle))
}

fn draw_polyline(
    image: &mut Image,
    points: &[Point],
    closed: bool,
    transform: Transform,
    brush: Brush,
) -> Result<()> {
    for pair in points.windows(2) {
        draw_line(
            image,
            transform.map(&pair[0]),
            transform.map(&pair[1]),
            brush,
        )?;
    }
    if closed && points.len() > 2 {
        draw_line(
            image,
            transform.map(&points[points.len() - 1]),
            transform.map(&points[0]),
            brush,
        )?;
    }
    Ok(())
}

fn include_circle(bounds: &mut Bounds, center: &Point, radius: f64) -> Result<()> {
    if !radius.is_finite() || radius < 0.0 {
        return Err(Error::Decode("invalid DXF circle radius".into()));
    }
    bounds.include(&Point::new(center.x - radius, center.y - radius, 0.0))?;
    bounds.include(&Point::new(center.x + radius, center.y + radius, 0.0))
}

fn include_arc(bounds: &mut Bounds, arc: &Arc) -> Result<()> {
    if !arc.radius.is_finite() || arc.radius < 0.0 {
        return Err(Error::Decode("invalid DXF arc radius".into()));
    }
    let start = arc.start_angle * PI / 180.0;
    let end = arc.end_angle * PI / 180.0;
    let sweep = angular_sweep(start, end)?;
    let point = |angle: f64| {
        Point::new(
            arc.center.x + arc.radius * angle.cos(),
            arc.center.y + arc.radius * angle.sin(),
            arc.center.z,
        )
    };
    bounds.include(&point(start))?;
    bounds.include(&point(start + sweep))?;
    for angle in [0.0, PI / 2.0, PI, 3.0 * PI / 2.0] {
        if parameter_on_arc(angle, start, sweep) {
            bounds.include(&point(angle))?;
        }
    }
    Ok(())
}

fn arc_points(arc: &Arc) -> Result<Vec<Point>> {
    let start = arc.start_angle * PI / 180.0;
    let sweep = angular_sweep(start, arc.end_angle * PI / 180.0)?;
    let steps = ((sweep / (5.0 * PI / 180.0)).ceil() as usize).max(1);
    Ok((0..=steps)
        .map(|index| {
            let angle = start + sweep * index as f64 / steps as f64;
            Point::new(
                arc.center.x + arc.radius * angle.cos(),
                arc.center.y + arc.radius * angle.sin(),
                arc.center.z,
            )
        })
        .collect())
}

fn entity_color(index: Option<u8>) -> [u8; 4] {
    match index {
        Some(1) => [255, 0, 0, 255],
        Some(2) => [255, 255, 0, 255],
        Some(3) => [0, 255, 0, 255],
        Some(4) => [0, 255, 255, 255],
        Some(5) => [0, 0, 255, 255],
        Some(6) => [255, 0, 255, 255],
        Some(8) => [128, 128, 128, 255],
        Some(9) => [192, 192, 192, 255],
        _ => [0, 0, 0, 255],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawing_with_entities(entities: &str) -> Drawing {
        let source = format!(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1015\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n{entities}0\nENDSEC\n0\nEOF\n"
        );
        Drawing::load(&mut Cursor::new(source.into_bytes())).unwrap()
    }

    fn pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
        let index = (y as usize * image.width() as usize + x as usize) * 4;
        image.as_rgba()[index..index + 4].try_into().unwrap()
    }

    fn has_color(image: &Image, color: [u8; 4]) -> bool {
        image.as_rgba().chunks_exact(4).any(|pixel| pixel == color)
    }

    const DRAWING: &[u8] = b"0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1015\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nLINE\n62\n1\n10\n0\n20\n0\n11\n10\n21\n10\n0\nCIRCLE\n62\n3\n10\n5\n20\n5\n40\n2\n0\nENDSEC\n0\nEOF\n";

    #[test]
    fn dxf_lines_and_circles_render_in_their_aci_colors() {
        let image = CadCodec.decode(DRAWING, &DecodeOptions::default()).unwrap();
        assert_eq!(image.dimensions(), (1024, 768));
        assert!(
            image
                .as_rgba()
                .chunks_exact(4)
                .any(|pixel| pixel == [255, 0, 0, 255])
        );
        assert!(
            image
                .as_rgba()
                .chunks_exact(4)
                .any(|pixel| pixel == [0, 255, 0, 255])
        );
    }

    #[test]
    fn bulge_segments_become_semicircles_with_signed_direction() {
        let start = LwPolylineVertex {
            x: 0.0,
            y: 0.0,
            bulge: 1.0,
            ..LwPolylineVertex::default()
        };
        let end = LwPolylineVertex {
            x: 10.0,
            y: 0.0,
            ..LwPolylineVertex::default()
        };
        let arc = bulge_arc(&start, &end).unwrap();
        assert!((arc.center.x - 5.0).abs() < 1e-9);
        assert!(arc.center.y.abs() < 1e-9);
        assert!((arc.radius - 5.0).abs() < 1e-9);
        assert!((arc.start_angle.abs() - 180.0).abs() < 1e-9);
        assert!(arc.end_angle.abs() < 1e-9);
        let negative = bulge_arc(
            &LwPolylineVertex {
                bulge: -1.0,
                ..start
            },
            &end,
        )
        .unwrap();
        assert!(negative.start_angle.abs() < 1e-9);
        assert!((negative.end_angle.abs() - 180.0).abs() < 1e-9);
    }

    #[test]
    fn lightweight_polyline_bulge_renders() {
        let source = b"0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1015\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nLWPOLYLINE\n62\n3\n90\n2\n70\n0\n10\n0\n20\n0\n42\n1\n10\n10\n20\n0\n42\n0\n0\nENDSEC\n0\nEOF\n";
        let image = CadCodec.decode(source, &DecodeOptions::default()).unwrap();
        assert!(
            image
                .as_rgba()
                .chunks_exact(4)
                .any(|pixel| pixel == [0, 255, 0, 255])
        );
    }

    #[test]
    fn elliptical_arc_bounds_include_interior_extrema() {
        let drawing = drawing_with_entities(concat!(
            "0\nELLIPSE\n62\n4\n",
            "10\n10\n20\n20\n30\n0\n",
            "11\n10\n21\n0\n31\n0\n",
            "40\n0.5\n41\n-0.5235987755982988\n42\n0.5235987755982988\n",
        ));
        let prepared = prepare_entities(&drawing).unwrap();
        assert_eq!(prepared.len(), 1);
        assert!(matches!(prepared[0].geometry, Geometry::Ellipse(_)));
        let bounds = prepared_bounds(&prepared).unwrap();
        assert!((bounds.min_x - (10.0 + 10.0 * 3.0_f64.sqrt() / 2.0)).abs() < 1e-9);
        assert!((bounds.max_x - 20.0).abs() < 1e-9);
        assert!((bounds.min_y - 17.5).abs() < 1e-9);
        assert!((bounds.max_y - 22.5).abs() < 1e-9);
        let image = render_drawing(&drawing, 160, 160).unwrap();
        assert!(has_color(&image, [0, 255, 255, 255]));
    }

    #[test]
    fn elliptical_arc_sampling_preserves_order_across_zero() {
        let drawing = drawing_with_entities(concat!(
            "0\nELLIPSE\n10\n0\n20\n0\n11\n10\n21\n0\n",
            "40\n0.5\n41\n6.108652382980153\n42\n6.457718232379019\n",
        ));
        let prepared = prepare_entities(&drawing).unwrap();
        let Geometry::Ellipse(ellipse) = &prepared[0].geometry else {
            panic!("expected ellipse");
        };
        let points = ellipse.points();
        let start = points.first().unwrap();
        let end = points.last().unwrap();
        assert_eq!(start, &ellipse.point(ellipse.start));
        assert_eq!(end, &ellipse.point(ellipse.start + ellipse.sweep));
        assert!(start.y < 0.0 && end.y > 0.0);
        assert!(
            points
                .windows(2)
                .any(|pair| pair[0].y <= 0.0 && pair[1].y >= 0.0)
        );
        assert!(points.iter().all(|point| point.x > 0.0));
    }

    #[test]
    fn solid_and_trace_use_dxf_corner_order_and_fill_quads() {
        for kind in ["SOLID", "TRACE"] {
            let source = format!(
                "0\n{kind}\n62\n1\n10\n0\n20\n0\n11\n10\n21\n0\n12\n0\n22\n10\n13\n10\n23\n10\n"
            );
            let drawing = drawing_with_entities(&source);
            let image = render_drawing(&drawing, 120, 120).unwrap();
            assert_eq!(pixel(&image, 60, 60), [255, 0, 0, 255], "{kind}");
            assert_eq!(pixel(&image, 20, 100), [255, 0, 0, 255], "{kind}");
        }
    }

    #[test]
    fn face3d_fills_quads_and_triangles_without_inventing_area() {
        let quad = drawing_with_entities(concat!(
            "0\n3DFACE\n62\n3\n",
            "10\n0\n20\n0\n11\n10\n21\n0\n12\n10\n22\n10\n13\n0\n23\n10\n",
        ));
        let image = render_drawing(&quad, 120, 120).unwrap();
        assert_eq!(pixel(&image, 60, 60), [0, 255, 0, 255]);

        let triangle = drawing_with_entities(concat!(
            "0\n3DFACE\n62\n3\n",
            "10\n0\n20\n0\n11\n10\n21\n0\n",
            "12\n0\n22\n10\n13\n0\n23\n10\n",
        ));
        let image = render_drawing(&triangle, 120, 120).unwrap();
        assert_eq!(pixel(&image, 30, 90), [0, 255, 0, 255]);
        assert_eq!(pixel(&image, 90, 30), [255, 255, 255, 255]);
    }

    #[test]
    fn point_entities_render_as_visible_marks() {
        let drawing = drawing_with_entities("0\nPOINT\n62\n5\n10\n2\n20\n3\n30\n0\n");
        let image = render_drawing(&drawing, 128, 128).unwrap();
        assert_eq!(pixel(&image, 64, 64), [0, 0, 255, 255]);
    }

    #[test]
    fn plain_text_and_multiline_mtext_render_with_bundled_fonts() {
        let text = drawing_with_entities("0\nTEXT\n62\n5\n10\n0\n20\n0\n40\n10\n1\nHi\n");
        let image = render_drawing(&text, 256, 128).unwrap();
        assert!(has_color(&image, [0, 0, 255, 255]));

        let mtext = drawing_with_entities(concat!(
            "0\nMTEXT\n62\n5\n10\n0\n20\n0\n40\n10\n41\n100\n71\n1\n",
            "3\nA\n1\n\\PB\n",
        ));
        let image = render_drawing(&mtext, 256, 128).unwrap();
        assert!(has_color(&image, [0, 0, 255, 255]));
    }

    #[test]
    fn unsupported_text_transformations_are_explicit_errors() {
        let drawing = drawing_with_entities("0\nTEXT\n10\n0\n20\n0\n40\n10\n1\nRotated\n50\n45\n");
        assert!(matches!(
            render_drawing(&drawing, 256, 128),
            Err(Error::Unsupported(_))
        ));
    }

    #[test]
    fn circular_arc_bounds_do_not_include_the_full_circle() {
        let drawing = drawing_with_entities("0\nARC\n10\n0\n20\n0\n40\n10\n50\n-30\n51\n30\n");
        let prepared = prepare_entities(&drawing).unwrap();
        let bounds = prepared_bounds(&prepared).unwrap();
        assert!((bounds.min_x - 10.0 * 3.0_f64.sqrt() / 2.0).abs() < 1e-9);
        assert!((bounds.max_x - 10.0).abs() < 1e-9);
        assert!((bounds.min_y + 5.0).abs() < 1e-9);
        assert!((bounds.max_y - 5.0).abs() < 1e-9);
    }

    #[test]
    fn invalid_dxf_is_rejected() {
        assert!(
            CadCodec
                .decode(b"not DXF", &DecodeOptions::default())
                .is_err()
        );
    }
}
