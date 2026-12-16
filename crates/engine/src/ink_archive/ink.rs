use super::{
    INVALID, LIMIT, Result,
    wire::{Message, records, take},
};
use papercraft_color::Color;
use papercraft_doc::{Document, InkStroke, NotebookPage, PenKind, PenSettings, StrokeSample};
use std::{collections::HashMap, sync::Arc};

#[derive(Default)]
pub(super) struct Budget {
    expanded: usize,
    image_bytes: usize,
    points: usize,
    records: usize,
}

fn word(data: &mut &[u8]) -> Result<usize> {
    Ok(u32::from_le_bytes(take(data, 4)?.try_into().map_err(|_| INVALID)?) as usize)
}

// Each compressed block may refer to the preceding 64 KiB of decoded data.
fn unpack(mut data: &[u8], budget: &mut Budget) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    loop {
        let tag = take(&mut data, 4)?;
        if tag == b"bv4$" {
            return Ok(output);
        }
        let n = word(&mut data)?;
        if n == 0 || n > 8 << 20 || output.len() + n > 8 << 20 || budget.expanded + n > 512 << 20 {
            return Err(LIMIT);
        }
        budget.expanded += n;
        match tag {
            b"bv4-" => output.extend_from_slice(take(&mut data, n)?),
            b"bv41" => {
                let len = word(&mut data)?;
                let compressed = take(&mut data, len)?;
                let offset = output.len();
                output.resize(offset + n, 0);
                let (history, target) = output.split_at_mut(offset);
                let decoded = lz4_flex::block::decompress_into_with_dict(
                    compressed,
                    target,
                    &history[offset.saturating_sub(65536)..],
                )
                .map_err(|_| INVALID)?;
                if decoded != n {
                    return Err(INVALID);
                }
            }
            _ => return Err(INVALID),
        }
    }
}

fn array<'a>(data: &mut &'a [u8], stride: usize) -> Result<&'a [u8]> {
    let n = word(data)?;
    take(data, n.checked_mul(stride).ok_or(LIMIT)?)
}

fn float(data: &mut &[u8]) -> Result<f32> {
    let x = f32::from_bits(word(data)? as u32);
    if !x.is_finite() || x.abs() > 1e6 {
        return Err(INVALID);
    }
    Ok(x)
}

#[derive(Clone, Copy)]
enum Layout {
    Ball,
    Pencil,
    Variable,
}

#[derive(Clone, Copy)]
struct Point {
    x: f32,
    y: f32,
    radius: f32,
}

impl Point {
    fn decode(mut data: &[u8], layout: Layout, width: f32) -> Result<Self> {
        let x = float(&mut data)?;
        let y = float(&mut data)?;
        let radius = match layout {
            Layout::Ball => width / 2.,
            Layout::Variable => float(&mut data)?,
            Layout::Pencil => {
                take(&mut data, 8)?;
                width * 0.5 * float(&mut data)?.clamp(0.2, 1.)
            }
        };
        Ok(Self {
            x,
            y,
            radius: radius.clamp(0.01, 100.),
        })
    }
    fn midpoint(self, other: Self) -> Self {
        Self {
            x: (self.x + other.x) * 0.5,
            y: (self.y + other.y) * 0.5,
            radius: (self.radius + other.radius) * 0.5,
        }
    }
}

// TPL stores a move list and quadratic segments separately. The flags merge
// them back into drawing order, including breaks left by partial erasing.
fn paths(mut data: &[u8], budget: &mut Budget) -> Result<Option<(Layout, Vec<Vec<Point>>)>> {
    if take(&mut data, 4)? != b"tpl\0" || word(&mut data)? != data.len() + 8 {
        return Err(INVALID);
    }
    let end = data.iter().position(|&x| x == 0).ok_or(INVALID)?;
    let fmt = take(&mut data, end)?;
    take(&mut data, 3)?; // terminator and u16 version
    let width = if fmt.starts_with(b"vu") {
        float(&mut data)?
    } else {
        1.
    };
    let (layout, stride, prefix) = if fmt.starts_with(b"vuA(v)A(S(uu))A(S(uuuu))") {
        (Layout::Ball, 8, 0)
    } else if fmt.starts_with(b"vuA(v)A(S(uuuuu))A(S(uuuuuuuuuuu))") {
        (Layout::Pencil, 20, 4)
    } else if fmt.starts_with(b"vA(v)A(u)A(u)") || fmt.starts_with(b"vuA(v)A(u)A(u)") {
        (Layout::Variable, 12, 0)
    } else {
        return Ok(None);
    };
    let flags = array(&mut data, 2)?;
    let unit = if matches!(layout, Layout::Variable) {
        4
    } else {
        stride
    };
    let mut moves = array(&mut data, unit)?;
    let mut curves = array(&mut data, if unit == 4 { 4 } else { 2 * stride + prefix })?;
    let mut groups = Vec::new();
    let mut path = Vec::new();
    for &flag in flags.as_chunks::<2>().0 {
        if budget.points >= 3_000_000 {
            return Err(LIMIT);
        }
        if flag == [0, 0] {
            if !path.is_empty() {
                groups.push(std::mem::take(&mut path));
            }
            path.push(Point::decode(take(&mut moves, stride)?, layout, width)?);
            budget.points += 1;
        } else {
            let Some(&start) = path.last() else {
                return Ok(None);
            };
            take(&mut curves, prefix)?;
            let control = Point::decode(take(&mut curves, stride)?, layout, width)?;
            let end = Point::decode(take(&mut curves, stride)?, layout, width)?;
            path.push(start.midpoint(end).midpoint(control));
            path.push(end);
            budget.points += 2;
        }
    }
    if !path.is_empty() {
        groups.push(path);
    }
    Ok(Some((layout, groups)))
}

pub(super) fn read(
    data: &[u8],
    doc: &mut Document,
    page: &mut NotebookPage,
    scale: f32,
    budget: &mut Budget,
) -> Result<bool> {
    let mut metadata = HashMap::new();
    let mut partial = false;
    records(data, |m| {
        budget.records += 1;
        if budget.records > 600_000 {
            return Err(LIMIT);
        }
        if !m.bytes(1).is_empty() {
            metadata.insert(m.bytes(1), (m.number(3) == 1, m.number(9)));
        } else if m.bytes(7).is_empty() && m.bytes(13).is_empty() {
            // Typed text (field 13) is converted separately; anything else is unknown.
            partial = true;
        }
        Ok(())
    })?;
    records(data, |m| {
        if m.bytes(7).is_empty() {
            return Ok(());
        }
        let ink = m.nested(7)?;
        let (deleted, order) = metadata.get(ink.bytes(1)).copied().unwrap_or_default();
        if deleted {
            return Ok(());
        }
        let packed = ink.bytes(2);
        if !packed.starts_with(b"bv4") {
            partial = true;
            return Ok(());
        }
        let Some((layout, mut groups)) = paths(&unpack(packed, budget)?, budget)? else {
            partial = true;
            return Ok(());
        };
        let color = ink.nested(4)?;
        let offset = ink.nested(6)?;
        let opacity = color.float(4, 1.).clamp(0., 1.);
        let kind = if ink.number(5) == 1 || opacity < 0.95 {
            PenKind::Highlighter
        } else if matches!(layout, Layout::Pencil) {
            PenKind::Pencil
        } else {
            PenKind::BallPen
        };
        let dx = offset.float(1, 0.);
        let dy = offset.float(2, 0.);
        if groups.is_empty() && !ink.bytes(9).is_empty() {
            let shape = ink.nested(9)?;
            let line = shape.nested(1)?;
            let mut path = Vec::new();
            for vertex in line.repeated(1) {
                budget.points += 1;
                if budget.points > 3_000_000 {
                    return Err(LIMIT);
                }
                let coord = Message::parse(vertex)?;
                path.push(Point {
                    x: coord.float(1, 0.),
                    y: coord.float(2, 0.),
                    radius: shape.float(15, 1.).clamp(0.02, 200.) / 2.,
                });
            }
            if !path.is_empty() {
                groups.push(path);
            }
        }
        if groups.is_empty() {
            partial = true;
        }
        for path in groups {
            if page.strokes.len() >= 100_000 || path.len() > 200_000 {
                return Err(LIMIT);
            }
            let max_radius = path.iter().map(|p| p.radius).fold(0.01, f32::max);
            let mut pen = PenSettings::for_kind(kind);
            pen.size = 2. * max_radius * scale;
            pen.color = Color::new(
                color.float(1, 0.),
                color.float(2, 0.),
                color.float(3, 0.),
                1.,
            )
            .sanitized();
            if kind != PenKind::Highlighter || opacity < 0.95 {
                pen.opacity = opacity;
            }
            pen.pressure_enabled = !matches!(layout, Layout::Ball);
            pen.pressure_size_min = 0.;
            pen.velocity_pressure_simulation = false;
            let points = path
                .into_iter()
                .map(|p| {
                    StrokeSample::from_xy_pressure(
                        f64::from((p.x + dx) * scale),
                        f64::from((p.y + dy) * scale),
                        p.radius / max_radius,
                    )
                })
                .collect();
            let stroke =
                InkStroke::new(doc.alloc_stroke_id(), pen, Vec::new(), points).with_z_order(order);
            page.strokes.push(Arc::new(stroke));
        }
        Ok(())
    })?;
    page.strokes
        .sort_by_key(|s| (s.pen.kind != PenKind::Highlighter, s.z_order));
    for (i, stroke) in page.strokes.iter_mut().enumerate() {
        Arc::make_mut(stroke).z_order = i as u64 + 1;
    }
    Ok(partial)
}

pub(super) fn images(
    data: &[u8],
    page: &mut NotebookPage,
    scale: f32,
    mut read: impl FnMut(&str) -> Result<Vec<u8>>,
    budget: &mut Budget,
) -> Result<bool> {
    use papercraft_doc::{MAX_PAGE_IMAGE_BYTES, MAX_PAGE_IMAGES, PageImage};
    let mut deleted = std::collections::HashSet::new();
    records(data, |m| {
        if m.number(3) == 1 {
            deleted.insert(m.bytes(1));
        }
        Ok(())
    })?;
    let mut total = 0;
    let mut partial = false;
    records(data, |m| {
        // Image payloads are embedded in field 1, unlike the 36-byte metadata IDs.
        if m.bytes(1).len() <= 36 {
            return Ok(());
        }
        let image = m.nested(1)?;
        if deleted.contains(image.bytes(1)) {
            return Ok(());
        }
        if image.bytes(4).is_empty() {
            partial = true;
            return Ok(());
        }
        if page.images.len() >= MAX_PAGE_IMAGES {
            return Err(LIMIT);
        }
        let rect = image.nested(2)?;
        let origin = rect.nested(1)?;
        let size = rect.nested(2)?;
        let scaled = |m: &Message, field| f64::from(m.float(field, 0.) * scale);
        let raw = read(image.text(4)?)?;
        let (pixel_width, pixel_height, png) =
            crate::commands::decode_and_normalize_image("notebook.load", &raw)
                .map_err(|_| "Unsupported embedded image.")?;
        total += png.len();
        budget.image_bytes += png.len();
        if total > MAX_PAGE_IMAGE_BYTES || budget.image_bytes > 128 << 20 {
            return Err(LIMIT);
        }
        page.images.push(Arc::new(
            PageImage {
                x: scaled(&origin, 1),
                y: scaled(&origin, 2),
                width: scaled(&size, 1),
                height: scaled(&size, 2),
                pixel_width,
                pixel_height,
                png_bytes: Arc::new(png),
                ..Default::default()
            }
            .sanitized(),
        ));
        Ok(())
    })?;
    Ok(partial)
}
