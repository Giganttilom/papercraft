//! Read zipped ink notebooks and exported notebook folders locally, without
//! extracting any paths to disk.
mod folder;
mod ink;
mod text;
mod wire;

pub use folder::{
    ArchiveImport, ArchiveImportReport, ImportedNotebook, MAX_FOLDER_ARCHIVE_BYTES,
    NotebookArchiveKind, PreparedArchiveImport, archive_kind,
};

use papercraft_compose::{PdfDocumentSummary, inspect_pdf, pdf_pt_to_page_size};
use papercraft_doc::{
    Document, EmbeddedPdf, NotebookPage, PaperColor, PaperTemplate, PdfPageBackdrop,
};
use std::{
    collections::HashMap,
    io::{Cursor, Read},
    sync::Arc,
};
use wire::records;

type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "Invalid or unsupported ink notebook archive.";
const LIMIT: &str = "Ink notebook exceeds the import size limit.";

struct Archive<'a> {
    zip: zip::ZipArchive<Cursor<&'a [u8]>>,
    remaining: usize,
}

impl Archive<'_> {
    fn read(&mut self, path: &str) -> Result<Vec<u8>> {
        let member = self.zip.by_name(path).map_err(|_| INVALID)?;
        let size = usize::try_from(member.size()).map_err(|_| LIMIT)?;
        self.remaining = self.remaining.checked_sub(size).ok_or(LIMIT)?;
        let mut data = Vec::new();
        member
            .take(size as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| INVALID)?;
        if data.len() != size {
            return Err(INVALID);
        }
        Ok(data)
    }
}

#[derive(Default)]
struct PageInfo<'a> {
    template: &'a str,
    order: &'a str,
    timestamp: u64,
    deleted: bool,
}

struct Template<'a> {
    attachment: &'a str,
    index: usize,
    width: f32,
    height: f32,
}

#[derive(Default)]
struct Events<'a> {
    templates: HashMap<&'a str, Template<'a>>,
    pages: HashMap<&'a str, PageInfo<'a>>,
}

fn events(data: &[u8]) -> Result<Events<'_>> {
    let mut events = Events::default();
    records(data, |record| {
        if !record.bytes(2).is_empty() {
            let m = record.nested(2)?;
            let size = m.nested(8)?;
            events.templates.insert(
                m.text(2)?,
                Template {
                    attachment: m.text(4)?,
                    index: usize::try_from(m.number(5).saturating_sub(1)).map_err(|_| INVALID)?,
                    width: size.float(1, 0.),
                    height: size.float(2, 0.),
                },
            );
        }
        for kind in [54, 55, 56, 3] {
            if record.bytes(kind).is_empty() {
                continue;
            }
            let m = record.nested(kind)?;
            let id = m.text(2)?;
            if id.is_empty() {
                continue;
            }
            let page = events.pages.entry(id).or_default();
            if kind == 56 {
                page.deleted = true;
                continue;
            }
            if kind != 55 {
                page.template = m.nested(3)?.text(1)?;
            }
            if kind != 3 && m.number(14) >= page.timestamp {
                page.timestamp = m.number(14);
                page.order = m.nested(if kind == 55 { 3 } else { 4 })?.text(1)?;
            }
        }
        if events.pages.len() + events.templates.len() > 50000 {
            return Err(LIMIT);
        }
        Ok(())
    })?;
    Ok(events)
}

impl Events<'_> {
    fn page(&self, id: &str) -> Option<&PageInfo<'_>> {
        // The note object is commonly assigned the UUID immediately after its page.
        self.pages.get(id).or_else(|| {
            let previous = uuid::Uuid::parse_str(id).ok()?.as_u128().checked_sub(1)?;
            self.pages.get(
                uuid::Uuid::from_u128(previous)
                    .to_string()
                    .to_ascii_uppercase()
                    .as_str(),
            )
        })
    }
}

#[derive(Default)]
struct Backgrounds<'a> {
    paths: HashMap<&'a str, &'a str>,
    loaded: HashMap<&'a str, (usize, PdfDocumentSummary)>,
}

impl<'a> Backgrounds<'a> {
    fn page(
        &mut self,
        archive: &mut Archive,
        doc: &mut Document,
        template: Option<&Template<'a>>,
    ) -> Result<(NotebookPage, f32)> {
        let (mut width, mut height) = (612., 792.);
        let mut backdrop = None;
        if let Some(t) = template {
            if t.width > 1. && t.height > 1. {
                width = t.width;
                height = t.height;
            }
            if !t.attachment.is_empty() {
                if !self.loaded.contains_key(t.attachment) {
                    let path = self
                        .paths
                        .get(t.attachment)
                        .ok_or("Missing notebook background.")?;
                    let bytes = Arc::new(archive.read(path)?);
                    let summary = inspect_pdf(bytes.clone(), 10000)
                        .map_err(|_| "Unsupported notebook background PDF.")?;
                    let index = doc.pdf_documents.len();
                    doc.pdf_documents.push(EmbeddedPdf {
                        name: format!("Paper {}.pdf", index + 1),
                        bytes,
                    });
                    self.loaded.insert(t.attachment, (index, summary));
                }
                let (pdf_index, summary) = self.loaded.get(t.attachment).ok_or(INVALID)?;
                let metrics = summary.pages.get(t.index).ok_or(INVALID)?;
                if t.width <= 1. || t.height <= 1. {
                    width = metrics.page_width as f32 / 2.;
                    height = metrics.page_height as f32 / 2.;
                }
                backdrop = Some(PdfPageBackdrop {
                    pdf_index: *pdf_index,
                    page_index: t.index,
                });
            }
        }
        let (w, h) = pdf_pt_to_page_size(width, height);
        let mut page = NotebookPage::new(w, h, PaperTemplate::Blank, PaperColor::PureWhite);
        page.pdf_backdrop = backdrop;
        Ok((page, w as f32 / width))
    }
}

/// A converted notebook plus plain-English notes about content that could not be kept.
pub struct Imported {
    pub doc: Document,
    pub warnings: Vec<String>,
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Converts one zipped ink notebook (the bytes of a single notebook archive).
pub(crate) fn import(bytes: &[u8], name: Option<&str>) -> Result<Imported> {
    if bytes.len() > 256 << 20 {
        return Err(LIMIT);
    }
    let zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| INVALID)?;
    if zip.len() > 50000 {
        return Err(LIMIT);
    }
    let mut archive = Archive {
        zip,
        remaining: 256 << 20,
    };
    let notes = archive.read("index.notes.pb")?;
    let history = archive.read("index.events.pb")?;
    let events = events(&history)?;
    let attachments = if archive.zip.index_for_name("index.attachments.pb").is_some() {
        archive.read("index.attachments.pb")?
    } else {
        Vec::new()
    };
    let mut backgrounds = Backgrounds::default();
    records(&attachments, |m| {
        if !m.text(2)?.starts_with("attachments/") {
            return Err(INVALID);
        }
        backgrounds.paths.insert(m.text(1)?, m.text(2)?);
        if backgrounds.paths.len() > 50000 {
            return Err(LIMIT);
        }
        Ok(())
    })?;
    let mut entries = Vec::new();
    records(&notes, |m| {
        let path = m.text(2)?;
        if !path.starts_with("notes/") {
            return Err(INVALID);
        }
        let info = events.page(m.text(1)?);
        if !info.is_some_and(|p| p.deleted) {
            entries.push((path, info));
        }
        if entries.len() > 10000 {
            return Err(LIMIT);
        }
        Ok(())
    })?;
    if entries.is_empty() {
        return Err("No active notebook pages found.");
    }
    entries.sort_by_key(|(_, p)| p.map_or("", |v| v.order));
    let mut doc = Document::new(1224, 1584);
    doc.title = name
        .and_then(|n| n.rsplit(['/', '\\']).next())
        .map(|n| {
            n.rsplit_once('.')
                .filter(|(stem, _)| !stem.is_empty())
                .map_or(n, |(stem, _)| stem)
        })
        .map(folder::normalize_name)
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| "Imported notebook".to_owned());
    doc.pages.clear();
    let mut budget = ink::Budget::default();
    let mut partial = false;
    let mut chars = 0;
    let mut unsupported = text::Unsupported::default();
    let mut failed_text = 0;
    for (path, info) in entries {
        let template = info.and_then(|p| events.templates.get(p.template));
        partial |= template.is_none();
        let (mut page, scale) = backgrounds.page(&mut archive, &mut doc, template)?;
        let data = archive.read(path)?;
        partial |= ink::read(&data, &mut doc, &mut page, scale, &mut budget)?;
        partial |= ink::images(
            &data,
            &mut page,
            scale,
            |id| {
                let path = backgrounds.paths.get(id).ok_or("Missing embedded image.")?;
                archive.read(path)
            },
            &mut budget,
        )?;
        let typed = text::read(&data, &mut chars)?;
        doc.pages.push(page);
        unsupported.embeds += typed.unsupported.embeds;
        unsupported.strikethrough |= typed.unsupported.strikethrough;
        failed_text += typed.failed;
        if !typed.blocks.is_empty() {
            text::layout(&mut doc.pages, text::items(&typed.blocks, scale), scale);
        }
        if doc.pages.len() > 10000 {
            return Err(LIMIT);
        }
    }
    let mut warnings = Vec::new();
    if partial {
        warnings.push("Some page items or backgrounds could not be imported.".to_owned());
    }
    if failed_text > 0 {
        warnings.push(format!(
            "{} could not be read.",
            plural(failed_text, "typed text element", "typed text elements")
        ));
    }
    if unsupported.embeds > 0 {
        warnings.push(format!(
            "{} inside typed text {} skipped.",
            plural(unsupported.embeds, "embedded object", "embedded objects"),
            if unsupported.embeds == 1 {
                "was"
            } else {
                "were"
            }
        ));
    }
    if unsupported.strikethrough {
        warnings.push("Strikethrough text was imported without the strike line.".to_owned());
    }
    doc.load_active_from_pages();
    Ok(Imported { doc, warnings })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
