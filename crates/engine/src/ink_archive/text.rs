//! Typed notes stored as a collaborative rich-text document (a binary Yjs v1 update).
//!
//! The update is applied to a fresh, private document so that edits, concurrent
//! insertions and deletions resolve exactly as they did on the original device.
//! Only the visible state is converted into native, editable [`TextItem`]s.
use super::{INVALID, LIMIT, Result, wire::records};
use papercraft_color::Color;
use papercraft_doc::{
    MAX_PAGE_TEXT_CHARS, MAX_PAGE_TEXT_ITEMS, MAX_TEXT_CHARS, MAX_TEXT_SPANS, NotebookPage,
    TextItem, TextSpan, sanitize_link_url,
};
use std::sync::Arc;
use yrs::{
    Any, Doc, Out, ReadTxn, Transact, Update, Xml, XmlFragment, XmlOut, XmlTextRef,
    types::text::{Diff, YChange},
    updates::decoder::Decode,
};

/// Largest accepted collaborative text update (compressed state of one text element).
const MAX_UPDATE_BYTES: usize = 16 << 20;
/// Total visible characters accepted per notebook, bounding memory and layout work.
pub(super) const MAX_NOTEBOOK_TEXT_CHARS: usize = 2_000_000;
const MAX_BLOCKS: usize = 20_000;
const MAX_DEPTH: usize = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum BlockKind {
    Title,
    Heading(u8),
    #[default]
    Paragraph,
    Bullet,
    Numbered,
    Check(bool),
    Quote,
    Code,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub code: bool,
    pub link: Option<String>,
    pub color: Option<Color>,
    pub highlight: Option<Color>,
}

impl Run {
    fn same_style(&self, other: &Self) -> bool {
        (self.bold, self.italic, self.underline, self.code)
            == (other.bold, other.italic, other.underline, other.code)
            && self.link == other.link
            && self.color == other.color
            && self.highlight == other.highlight
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Block {
    pub kind: BlockKind,
    pub indent: u8,
    pub runs: Vec<Run>,
}

/// Content that was recognized but cannot be represented natively.
#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct Unsupported {
    pub embeds: usize,
    pub strikethrough: bool,
}

#[derive(Default)]
pub(super) struct Decoded {
    pub blocks: Vec<Block>,
    pub unsupported: Unsupported,
}

/// Decodes the visible blocks of a collaborative text update.
pub(super) fn decode(update: &[u8], chars: &mut usize) -> Result<Decoded> {
    if update.len() > MAX_UPDATE_BYTES {
        return Err(LIMIT);
    }
    // Defense in depth: the decoder is fuzzed, but a malformed update must never take
    // the app down while other notebooks are still being imported.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| decode_inner(update, chars)))
        .unwrap_or(Err(INVALID))
}

fn decode_inner(update: &[u8], chars: &mut usize) -> Result<Decoded> {
    let update = Update::decode_v1(update).map_err(|_| INVALID)?;
    let doc = Doc::new();
    let content = doc.get_or_insert_xml_fragment("content");
    doc.transact_mut()
        .apply_update(update)
        .map_err(|_| INVALID)?;
    let txn = doc.transact();
    let mut out = Decoded::default();
    for child in content.children(&txn) {
        visit(&txn, child, 0, &mut out, chars)?;
    }
    Ok(out)
}

fn attr_text(value: Option<Out>) -> Option<String> {
    match value? {
        Out::Any(Any::String(s)) => Some(s.to_string()),
        Out::Any(Any::Number(n)) => Some(n.to_string()),
        Out::Any(Any::Bool(b)) => Some(b.to_string()),
        _ => None,
    }
}

fn block_kind(kind: &str, checked: bool) -> BlockKind {
    let kind = kind.trim().to_ascii_lowercase();
    match kind.as_str() {
        "title" => BlockKind::Title,
        "h1" | "heading" | "heading1" | "header" => BlockKind::Heading(1),
        "h2" | "heading2" | "subtitle" | "subheading" => BlockKind::Heading(2),
        "h3" | "h4" | "h5" | "h6" | "heading3" => BlockKind::Heading(3),
        "ul" | "li" | "bullet" | "bullets" | "bulleted" | "bulletlist" | "unordered" => {
            BlockKind::Bullet
        }
        "ol" | "number" | "numbered" | "numberlist" | "ordered" => BlockKind::Numbered,
        "todo" | "task" | "check" | "checkbox" | "checklist" | "checked" => {
            BlockKind::Check(checked || kind == "checked")
        }
        "quote" | "blockquote" => BlockKind::Quote,
        "code" | "pre" | "codeblock" => BlockKind::Code,
        _ => BlockKind::Paragraph,
    }
}

fn is_true(value: Option<String>) -> bool {
    value.is_some_and(|v| matches!(v.as_str(), "true" | "1" | "checked" | "done"))
}

fn visit<T: ReadTxn>(
    txn: &T,
    node: XmlOut,
    depth: usize,
    out: &mut Decoded,
    chars: &mut usize,
) -> Result<()> {
    if depth > MAX_DEPTH || out.blocks.len() >= MAX_BLOCKS {
        return Err(LIMIT);
    }
    match node {
        XmlOut::Text(text) => {
            let checked = is_true(attr_text(text.get_attribute(txn, "checked")));
            let kind = attr_text(text.get_attribute(txn, "type"))
                .map_or(BlockKind::Paragraph, |k| block_kind(&k, checked));
            let indent = attr_text(text.get_attribute(txn, "indent"))
                .or_else(|| attr_text(text.get_attribute(txn, "level")))
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite())
                .map_or(0, |v| v.clamp(0., 8.) as u8);
            let mut block = Block {
                kind,
                indent,
                runs: Vec::new(),
            };
            runs(txn, &text, &mut block, out, chars)?;
            out.blocks.push(block);
        }
        XmlOut::Element(element) => {
            let tag = element.try_tag().map(|t| t.to_string()).unwrap_or_default();
            let checked = is_true(attr_text(element.get_attribute(txn, "checked")));
            let before = out.blocks.len();
            for child in element.children(txn) {
                visit(txn, child, depth + 1, out, chars)?;
            }
            // Containers such as list wrappers style the paragraphs they contain.
            let kind = block_kind(&tag, checked);
            if kind != BlockKind::Paragraph {
                for block in &mut out.blocks[before..] {
                    if block.kind == BlockKind::Paragraph {
                        block.kind = kind;
                    }
                }
            }
        }
        XmlOut::Fragment(fragment) => {
            for child in fragment.children(txn) {
                visit(txn, child, depth + 1, out, chars)?;
            }
        }
    }
    Ok(())
}

fn color_attr(value: &Any) -> Option<Color> {
    let Any::String(raw) = value else {
        return None;
    };
    Color::from_hex(raw.trim()).map(|c| c.sanitized())
}

fn link_attr(value: &Any) -> Option<String> {
    match value {
        Any::String(url) => sanitize_link_url(url),
        Any::Map(map) => ["href", "url", "link"]
            .iter()
            .find_map(|key| match map.get(*key) {
                Some(Any::String(url)) => sanitize_link_url(url),
                _ => None,
            }),
        _ => None,
    }
}

fn truthy(value: &Any) -> bool {
    !matches!(value, Any::Null | Any::Undefined | Any::Bool(false))
}

fn runs<T: ReadTxn>(
    txn: &T,
    text: &XmlTextRef,
    block: &mut Block,
    out: &mut Decoded,
    chars: &mut usize,
) -> Result<()> {
    use yrs::Text;
    let diff: Vec<Diff<YChange>> = text.diff(txn, YChange::identity);
    for part in diff {
        let content = match part.insert {
            Out::Any(Any::String(s)) => s.to_string(),
            _ => {
                out.unsupported.embeds += 1;
                continue;
            }
        };
        *chars += content.chars().count();
        if *chars > MAX_NOTEBOOK_TEXT_CHARS {
            return Err(LIMIT);
        }
        let mut run = Run {
            text: content,
            ..Run::default()
        };
        if let Some(attrs) = part.attributes {
            for (key, value) in attrs.iter() {
                match key.to_ascii_lowercase().as_str() {
                    "bold" | "b" | "strong" => run.bold = truthy(value),
                    "italic" | "i" | "em" | "emphasis" => run.italic = truthy(value),
                    "underline" | "u" => run.underline = truthy(value),
                    "strike" | "strikethrough" | "s" | "del" => {
                        out.unsupported.strikethrough |= truthy(value);
                    }
                    "code" | "monospace" => run.code = truthy(value),
                    "link" | "href" | "url" | "a" => run.link = link_attr(value),
                    "color" | "textcolor" | "foreground" => run.color = color_attr(value),
                    "highlight" | "background" | "backgroundcolor" | "mark" => {
                        run.highlight = color_attr(value)
                            .or_else(|| truthy(value).then(|| Color::new(1.0, 0.92, 0.23, 0.6)));
                    }
                    _ => {}
                }
            }
        }
        match block.runs.last_mut() {
            Some(last) if last.same_style(&run) => last.text.push_str(&run.text),
            _ => block.runs.push(run),
        }
    }
    Ok(())
}

/// Typed text found on one page note.
#[derive(Default)]
pub(super) struct PageText {
    pub blocks: Vec<Block>,
    pub unsupported: Unsupported,
    pub failed: usize,
}

/// Collects the typed text elements of a page note, skipping deleted elements.
///
/// Search and handwriting-recognition indexes are stored elsewhere in the archive and
/// are intentionally never read, so recognized text is not duplicated.
pub(super) fn read(data: &[u8], chars: &mut usize) -> Result<PageText> {
    let mut deleted = std::collections::HashSet::new();
    records(data, |m| {
        if m.number(3) == 1 && !m.bytes(1).is_empty() {
            deleted.insert(m.bytes(1));
        }
        Ok(())
    })?;
    let mut page = PageText::default();
    records(data, |m| {
        if m.bytes(13).is_empty() {
            return Ok(());
        }
        let element = m.nested(13)?;
        if deleted.contains(element.bytes(1)) || element.bytes(10).is_empty() {
            return Ok(());
        }
        match decode(element.bytes(10), chars) {
            Ok(decoded) => {
                page.unsupported.embeds += decoded.unsupported.embeds;
                page.unsupported.strikethrough |= decoded.unsupported.strikethrough;
                page.blocks.extend(decoded.blocks);
            }
            // The notebook-wide budget is exhausted: stop instead of reporting each element.
            Err(LIMIT) if *chars > MAX_NOTEBOOK_TEXT_CHARS => return Err(LIMIT),
            Err(_) => page.failed += 1,
        }
        Ok(())
    })?;
    Ok(page)
}

/// Typographic sizes in original page points.
fn style(kind: BlockKind) -> (f32, bool) {
    match kind {
        BlockKind::Title => (28., true),
        BlockKind::Heading(1) => (24., true),
        BlockKind::Heading(2) => (20., true),
        BlockKind::Heading(_) => (18., true),
        _ => (16., false),
    }
}

/// Converts blocks into self-contained text items with UTF-8 span formatting.
///
/// Consecutive list and body paragraphs are kept in separate items so that each stays
/// below the native per-item character limit and can be moved individually.
pub(super) fn items(blocks: &[Block], scale: f32) -> Vec<TextItem> {
    let mut items = Vec::new();
    let mut number = 0usize;
    for block in blocks {
        number = if block.kind == BlockKind::Numbered {
            number + 1
        } else {
            0
        };
        let (size, heading) = style(block.kind);
        let indent = "    ".repeat(usize::from(block.indent));
        let prefix = match block.kind {
            BlockKind::Bullet => format!("{indent}• "),
            BlockKind::Numbered => format!("{indent}{number}. "),
            BlockKind::Check(true) => format!("{indent}[x] "),
            BlockKind::Check(false) => format!("{indent}[ ] "),
            BlockKind::Quote => format!("{indent}│ "),
            _ => indent,
        };
        let mut item = TextItem {
            size: size * scale,
            ..TextItem::default()
        };
        if block.kind == BlockKind::Code {
            item.font = papercraft_doc::TextFont::Monospace;
        }
        if block.kind == BlockKind::Quote {
            item.color = Color::new(0.35, 0.35, 0.4, 1.);
        }
        let mut text = prefix;
        let mut spans = Vec::new();
        for run in &block.runs {
            let start = text.len();
            text.push_str(&run.text);
            // Keep hidden link targets visible so the native URL detection can open them.
            if let Some(url) = &run.link
                && !run.text.contains(url.as_str())
            {
                text.push_str(&format!(" ({url})"));
            }
            let span = TextSpan {
                start,
                end: text.len(),
                bold: run.bold || heading,
                italic: run.italic,
                underline: run.underline,
                highlight: run.highlight,
                font: run.code.then_some(papercraft_doc::TextFont::Monospace),
                size: None,
                color: run.color,
            };
            if span.has_style() && span.end > span.start {
                spans.push(span);
            }
        }
        // Empty paragraphs keep vertical rhythm but carry no editable content.
        if text.trim().is_empty() {
            items.push(TextItem::default());
            continue;
        }
        for (part, part_spans) in split(&text, &spans) {
            items.push(
                TextItem {
                    text: part,
                    spans: part_spans,
                    ..item.clone()
                }
                .sanitized(),
            );
        }
    }
    items
}

/// Splits text exceeding the native item limit at line (or character) boundaries.
fn split(text: &str, spans: &[TextSpan]) -> Vec<(String, Vec<TextSpan>)> {
    let mut parts = Vec::new();
    let mut rest = text;
    let mut offset = 0;
    while !rest.is_empty() {
        let mut end = rest.len();
        if rest.chars().count() > MAX_TEXT_CHARS {
            let hard = rest
                .char_indices()
                .nth(MAX_TEXT_CHARS)
                .map_or(rest.len(), |(i, _)| i);
            end = rest[..hard].rfind('\n').filter(|&i| i > 0).unwrap_or(hard);
        }
        let (chunk, tail) = rest.split_at(end);
        let local: Vec<TextSpan> = spans
            .iter()
            .filter(|s| s.end > offset && s.start < offset + end)
            .take(MAX_TEXT_SPANS)
            .map(|s| TextSpan {
                start: s.start.max(offset) - offset,
                end: s.end.min(offset + end) - offset,
                ..s.clone()
            })
            .collect();
        parts.push((chunk.to_string(), local));
        let skip = usize::from(tail.starts_with('\n'));
        offset += end + skip;
        rest = &tail[skip..];
    }
    parts
}

/// Places items top to bottom inside the page margins, continuing on copies of the
/// page (same paper and background) whenever the text column is full.
pub(super) fn layout(pages: &mut Vec<NotebookPage>, items: Vec<TextItem>, scale: f32) -> usize {
    let Some(template) = pages.last().cloned() else {
        return 0;
    };
    let width = f64::from(template.width);
    let height = f64::from(template.height);
    let margin_x = (width * 0.07).max(8.);
    let margin_top = (height * 0.05).max(8.);
    let bottom = height - height * 0.05;
    let column = (width - 2. * margin_x).max(64.) as f32;
    let mut added = 0;
    let mut y = margin_top;
    let mut z = pages.last().map_or(0, NotebookPage::max_z_order);
    for mut item in items {
        let gap = f64::from(item.size * 0.45);
        if item.text.is_empty() {
            y += f64::from(16. * scale * 0.8);
            continue;
        }
        item.x = margin_x;
        item.max_width = Some(column);
        let (_, h) = papercraft_compose::measure_text_item_size(template.width, &item);
        let full = pages.last().is_some_and(|page| {
            page.texts.len() >= MAX_PAGE_TEXT_ITEMS
                || page
                    .texts
                    .iter()
                    .map(|t| t.text.chars().count())
                    .sum::<usize>()
                    + item.text.chars().count()
                    > MAX_PAGE_TEXT_CHARS
        });
        if full || (y + h > bottom && y > margin_top + 1.) {
            let mut next = NotebookPage::new(
                template.width,
                template.height,
                template.paper_template,
                template.paper_color,
            );
            next.pdf_backdrop = template.pdf_backdrop;
            next.backdrop_rotation = template.backdrop_rotation;
            next.custom_image_backdrop = template.custom_image_backdrop;
            next.custom_template_id = template.custom_template_id.clone();
            pages.push(next);
            added += 1;
            y = margin_top;
            z = 0;
        }
        item.y = y;
        z += 1;
        item.z_order = z;
        y += h + gap;
        if let Some(page) = pages.last_mut() {
            page.texts.push(Arc::new(item));
        }
    }
    added
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use yrs::{Text, XmlTextPrelim};

    fn update(build: impl FnOnce(&Doc)) -> Vec<u8> {
        let doc = Doc::new();
        build(&doc);
        doc.transact()
            .encode_state_as_update_v1(&yrs::StateVector::default())
    }

    #[test]
    fn recovers_visible_text_after_edits_and_deletions() {
        let bytes = update(|doc| {
            let content = doc.get_or_insert_xml_fragment("content");
            let mut txn = doc.transact_mut();
            let title = content.push_back(&mut txn, XmlTextPrelim::new("Über"));
            title.insert_attribute(&mut txn, "type", "title");
            let body = content.push_back(&mut txn, XmlTextPrelim::new("Hello world"));
            body.insert_attribute(&mut txn, "type", "p");
            body.remove_range(&mut txn, 5, 6);
            body.insert(&mut txn, 5, ", Straße");
            body.format(&mut txn, 0, 5, [("bold".into(), Any::Bool(true))].into());
            let list = content.push_back(&mut txn, XmlTextPrelim::new("first"));
            list.insert_attribute(&mut txn, "type", "ul");
            let link = content.push_back(&mut txn, XmlTextPrelim::new("docs"));
            link.format(
                &mut txn,
                0,
                4,
                [("link".into(), Any::String("https://example.org/a".into()))].into(),
            );
        });
        let mut chars = 0;
        let decoded = decode(&bytes, &mut chars).unwrap();
        let kinds: Vec<_> = decoded.blocks.iter().map(|b| b.kind).collect();
        assert_eq!(
            kinds,
            [
                BlockKind::Title,
                BlockKind::Paragraph,
                BlockKind::Bullet,
                BlockKind::Paragraph
            ]
        );
        let items = items(&decoded.blocks, 2.);
        let texts: Vec<_> = items.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Über",
                "Hello, Straße",
                "• first",
                "docs (https://example.org/a)"
            ]
        );
        assert_eq!(items[0].size, 56.);
        assert!(items[0].spans[0].bold);
        assert_eq!((items[1].spans[0].start, items[1].spans[0].end), (0, 5));
        assert!(items[1].spans[0].bold);
    }

    #[test]
    fn rejects_corrupt_updates_without_panicking() {
        let good = update(|doc| {
            let content = doc.get_or_insert_xml_fragment("content");
            let mut txn = doc.transact_mut();
            content.push_back(&mut txn, XmlTextPrelim::new("Text"));
        });
        let mut seed = 0x9e37_79b9_u32;
        for i in 0..2000 {
            let mut bytes = good.clone();
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let at = seed as usize % bytes.len();
            bytes[at] = (seed >> 8) as u8;
            if i % 5 == 0 {
                bytes.truncate(at);
            }
            let _ = decode(&bytes, &mut 0);
        }
        assert!(decode(&[0xff; 64], &mut 0).is_err());
        assert_eq!(
            decode(&vec![0; MAX_UPDATE_BYTES + 1], &mut 0).err(),
            Some(LIMIT)
        );
    }

    #[test]
    fn splits_long_paragraphs_below_the_native_limit() {
        let line = "a".repeat(1000);
        let text = vec![line; 9].join("\n");
        let span = TextSpan {
            start: 0,
            end: text.len(),
            bold: true,
            ..TextSpan::default()
        };
        let parts = split(&text, &[span]);
        assert_eq!(parts.len(), 3);
        assert!(
            parts
                .iter()
                .all(|(t, _)| t.chars().count() <= MAX_TEXT_CHARS)
        );
        // The two line breaks at the split points are consumed.
        assert_eq!(
            parts.iter().map(|(t, _)| t.len()).sum::<usize>() + 2,
            text.len()
        );
        assert_eq!(parts[2].1[0].end, parts[2].0.len());
    }
}
