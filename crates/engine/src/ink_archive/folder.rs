//! Exported notebook folders: a ZIP holding nested notebook archives plus an optional
//! metadata file describing folder colors and empty folders.
//!
//! Entry names are only ever used as logical library folder names and titles; nothing
//! is written to disk, so path traversal segments are simply discarded.
use super::{INVALID, Imported, LIMIT};
use papercraft_color::Color;
use papercraft_doc::{
    Document, FOLDER_COLOR_PRESETS, MAX_FOLDER_DEPTH, sanitize_folder_path, sanitize_notebook_title,
};
use std::io::{Cursor, Read};
use unicode_normalization::UnicodeNormalization;

/// Extension of a single zipped notebook archive.
pub(crate) const NOTEBOOK_EXTENSION: &str = "goodnotes";
/// Metadata file stored at the root of an exported folder.
const FOLDER_METADATA: &str = ".goodnotesmeta";
/// Largest exported folder accepted (the whole file is held in memory).
pub const MAX_FOLDER_ARCHIVE_BYTES: usize = 1 << 30;
/// Largest single notebook inside a folder (matches the single-notebook limit).
const MAX_NOTEBOOK_BYTES: u64 = 256 << 20;
/// Sum of all notebooks read from one folder export.
const MAX_TOTAL_NOTEBOOK_BYTES: u64 = 1 << 30;
const MAX_ENTRIES: usize = 20_000;
const MAX_METADATA_BYTES: u64 = 1 << 20;
const MAX_FOLDERS: usize = 1_000;
const MAX_NOTEBOOKS: usize = 1_000;

/// What a ZIP file contains, decided from its central directory only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotebookArchiveKind {
    /// A single zipped notebook.
    Notebook,
    /// An exported folder containing notebooks and subfolders.
    Folder,
    /// A ZIP file without importable notebooks.
    Other,
}

/// Classifies ZIP bytes without decompressing anything.
#[must_use]
pub fn archive_kind(bytes: &[u8]) -> NotebookArchiveKind {
    let Ok(zip) = zip::ZipArchive::new(Cursor::new(bytes)) else {
        return NotebookArchiveKind::Other;
    };
    if zip.index_for_name("index.notes.pb").is_some() {
        return NotebookArchiveKind::Notebook;
    }
    let folder = zip.file_names().take(MAX_ENTRIES).flatten().any(|name| {
        let lower = name.to_lowercase();
        let file = lower.rsplit(['/', '\\']).next().unwrap_or_default();
        !is_ignored(&lower) && (file == FOLDER_METADATA || has_notebook_extension(file))
    });
    if folder {
        NotebookArchiveKind::Folder
    } else {
        NotebookArchiveKind::Other
    }
}

fn has_notebook_extension(file: &str) -> bool {
    file.rsplit_once('.')
        .is_some_and(|(stem, ext)| !stem.is_empty() && ext.eq_ignore_ascii_case(NOTEBOOK_EXTENSION))
}

/// Operating-system metadata that never contains notebooks.
fn is_ignored(path: &str) -> bool {
    path.split(['/', '\\']).any(|part| {
        let lower = part.to_ascii_lowercase();
        lower == "__macosx"
            || lower == ".ds_store"
            || lower == "thumbs.db"
            || lower == "desktop.ini"
            || lower.starts_with("._")
    })
}

/// Composes decomposed Unicode (for example `U+0308` diaeresis) and drops controls.
#[must_use]
pub(crate) fn normalize_name(raw: &str) -> String {
    raw.nfc()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Splits an entry name into clean, composed path components.
fn components(raw: &str) -> Vec<String> {
    raw.split(['/', '\\'])
        .map(normalize_name)
        .filter(|part| !part.is_empty() && part != "." && part != "..")
        .collect()
}

/// Maps the color names written by the exporting app onto the library's folder palette.
fn folder_color(name: &str) -> Option<Color> {
    let lower = name.trim().to_ascii_lowercase();
    if lower.starts_with('#') {
        return Color::from_hex(&lower).map(Color::sanitized);
    }
    let preset = match lower.as_str() {
        "blue" | "lightblue" | "navy" | "indigo" => "Blue",
        "teal" | "cyan" | "mint" | "turquoise" => "Teal",
        "green" | "lime" => "Green",
        "yellow" | "amber" | "gold" | "brown" => "Amber",
        "orange" => "Orange",
        "red" => "Red",
        "pink" | "rose" | "magenta" => "Rose",
        "purple" | "violet" | "lavender" => "Purple",
        _ => return None,
    };
    FOLDER_COLOR_PRESETS
        .iter()
        .find(|(label, _)| *label == preset)
        .and_then(|(_, hex)| Color::from_hex(hex))
}

/// Library folder path, keeping at most the supported nesting depth.
fn library_folder(parts: &[String]) -> String {
    sanitize_folder_path(&parts[..parts.len().min(MAX_FOLDER_DEPTH)].join("/"))
}

/// Whether `parts` fits the library folder model unchanged.
fn fits_library(parts: &[String]) -> bool {
    parts.len() <= MAX_FOLDER_DEPTH && library_folder(parts).split('/').count() == parts.len()
}

/// A folder found in an export.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FolderPlan {
    pub path: String,
    pub color: Option<Color>,
    /// Listed in the metadata or as a directory entry (kept even when empty).
    pub explicit: bool,
}

#[derive(Clone, Debug)]
struct Entry {
    /// `None` for a single notebook (the whole archive).
    index: Option<usize>,
    folder: String,
    title: String,
}

/// A converted notebook ready to be added to the library.
pub struct ImportedNotebook {
    pub doc: Document,
    pub warnings: Vec<String>,
}

/// Outcome of an archive import, suitable for an import summary.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArchiveImportReport {
    pub source_name: String,
    /// `true` for exported folders, `false` for a single notebook.
    pub folder_export: bool,
    pub folders_created: usize,
    pub notebooks_imported: usize,
    pub pages_imported: usize,
    /// Titles of notebooks that were added (after duplicate renaming).
    pub notebook_titles: Vec<String>,
    /// `(notebook, note)` for content that could not be kept.
    pub unsupported: Vec<(String, String)>,
    /// `(notebook, reason)` for notebooks that could not be imported.
    pub failed: Vec<(String, String)>,
    /// Other files in the archive that were not notebooks.
    pub ignored_files: usize,
    /// Notebooks or folders nested deeper than the library supports, placed in their
    /// deepest supported parent folder instead.
    pub flattened: usize,
    /// Library folder that best represents the import (the top folder of a folder export).
    pub top_folder: Option<String>,
    /// Library index of the first notebook that was added.
    pub first_notebook: Option<usize>,
}

impl ArchiveImportReport {
    /// One-line, plain-English summary for status bars.
    #[must_use]
    pub fn status_line(&self) -> String {
        let s = |n: usize| if n == 1 { "" } else { "s" };
        let mut line = if self.folder_export {
            format!(
                "Imported {} notebook{} ({} page{}) and created {} folder{} from {}.",
                self.notebooks_imported,
                s(self.notebooks_imported),
                self.pages_imported,
                s(self.pages_imported),
                self.folders_created,
                s(self.folders_created),
                self.source_name
            )
        } else {
            format!(
                "Opened {} ({} page{}).",
                self.notebook_titles
                    .first()
                    .map_or("notebook", String::as_str),
                self.pages_imported,
                s(self.pages_imported)
            )
        };
        if !self.failed.is_empty() {
            line.push_str(&format!(
                " {} notebook{} could not be imported.",
                self.failed.len(),
                s(self.failed.len())
            ));
        }
        if !self.unsupported.is_empty() {
            line.push_str(" Some content could not be imported. Keep the original file.");
        }
        line
    }
}

/// Converted notebooks and folders waiting to be added to a session.
pub struct PreparedArchiveImport {
    pub(crate) notebooks: Vec<ImportedNotebook>,
    /// Folder paths (including empty ones) with their optional color.
    pub(crate) folders: Vec<FolderPlan>,
    pub(crate) report: ArchiveImportReport,
}

impl PreparedArchiveImport {
    #[must_use]
    pub fn report(&self) -> &ArchiveImportReport {
        &self.report
    }
}

/// An incremental import: [`ArchiveImport::step`] converts one notebook per call so that
/// callers can show progress, stay responsive and cancel between notebooks.
pub struct ArchiveImport {
    bytes: Vec<u8>,
    entries: Vec<Entry>,
    next: usize,
    total_read: u64,
    prepared: PreparedArchiveImport,
}

impl ArchiveImport {
    /// Reads the archive directory and plans the import without converting notebooks.
    ///
    /// # Errors
    /// Returns a user-facing message for unrelated, corrupt or oversized archives.
    pub fn open(bytes: Vec<u8>, source_name: Option<&str>) -> Result<Self, String> {
        let source = source_name
            .map(|n| n.rsplit(['/', '\\']).next().unwrap_or(n))
            .map(normalize_name)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "the selected file".to_owned());
        match archive_kind(&bytes) {
            NotebookArchiveKind::Notebook => {
                let title = notebook_title(&source);
                Ok(Self::with_entries(
                    bytes,
                    source,
                    false,
                    vec![Entry {
                        index: None,
                        folder: String::new(),
                        title,
                    }],
                    Vec::new(),
                    0,
                ))
            }
            NotebookArchiveKind::Folder => {
                if bytes.len() > MAX_FOLDER_ARCHIVE_BYTES {
                    return Err("This folder export is larger than the 1 GB import limit.".into());
                }
                let scan = scan_folder(&bytes)?;
                let mut job = Self::with_entries(
                    bytes,
                    source,
                    true,
                    scan.entries,
                    scan.folders,
                    scan.ignored,
                );
                job.prepared.report.flattened = scan.flattened;
                Ok(job)
            }
            NotebookArchiveKind::Other => {
                Err("This ZIP file does not contain notebooks that PaperCraft can import.".into())
            }
        }
    }

    fn with_entries(
        bytes: Vec<u8>,
        source_name: String,
        folder_export: bool,
        entries: Vec<Entry>,
        folders: Vec<FolderPlan>,
        ignored_files: usize,
    ) -> Self {
        let top_folder = folders
            .iter()
            .map(|f| f.path.as_str())
            .chain(entries.iter().map(|e| e.folder.as_str()))
            .filter(|p| !p.is_empty())
            .map(|p| p.split('/').next().unwrap_or(p).to_owned())
            .reduce(|a, b| {
                if a.eq_ignore_ascii_case(&b) {
                    a
                } else {
                    String::new()
                }
            })
            .filter(|p| !p.is_empty());
        Self {
            bytes,
            entries,
            next: 0,
            total_read: 0,
            prepared: PreparedArchiveImport {
                notebooks: Vec::new(),
                folders,
                report: ArchiveImportReport {
                    source_name,
                    folder_export,
                    ignored_files,
                    top_folder,
                    ..ArchiveImportReport::default()
                },
            },
        }
    }

    /// Number of notebooks found in the archive.
    #[must_use]
    pub fn total(&self) -> usize {
        self.entries.len()
    }

    /// Number of notebooks processed so far (imported or failed).
    #[must_use]
    pub fn completed(&self) -> usize {
        self.next
    }

    /// Title of the notebook the next [`Self::step`] converts.
    #[must_use]
    pub fn current_title(&self) -> Option<&str> {
        self.entries.get(self.next).map(|e| e.title.as_str())
    }

    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.next >= self.entries.len()
    }

    /// Converts the next notebook. A notebook that cannot be read is recorded as failed
    /// without affecting the others. Returns `true` once every notebook was processed.
    pub fn step(&mut self) -> bool {
        let Some(entry) = self.entries.get(self.next).cloned() else {
            return true;
        };
        self.next += 1;
        let result = match entry.index {
            None => super::import(&self.bytes, Some(&self.prepared.report.source_name)),
            Some(index) => self.read_nested(index).and_then(|data| {
                super::import(
                    &data,
                    Some(&format!("{}.{NOTEBOOK_EXTENSION}", entry.title)),
                )
            }),
        };
        let report = &mut self.prepared.report;
        match result {
            Ok(Imported { mut doc, warnings }) => {
                doc.title = entry.title.clone();
                doc.folder_path = entry.folder.clone();
                report
                    .unsupported
                    .extend(warnings.iter().map(|w| (entry.title.clone(), w.clone())));
                self.prepared
                    .notebooks
                    .push(ImportedNotebook { doc, warnings });
            }
            Err(reason) => report.failed.push((entry.title, reason.to_owned())),
        }
        self.is_finished()
    }

    /// Reads one nested notebook, borrowing stored (uncompressed) entries when possible.
    fn read_nested(&mut self, index: usize) -> Result<std::borrow::Cow<'_, [u8]>, &'static str> {
        let mut zip =
            zip::ZipArchive::new(Cursor::new(self.bytes.as_slice())).map_err(|_| INVALID)?;
        let (stored, start, size) = {
            let raw = zip.by_index_raw(index).map_err(|_| INVALID)?;
            if raw.encrypted() {
                return Err("The notebook is encrypted.");
            }
            (
                raw.compression() == zip::CompressionMethod::Stored,
                raw.data_start(),
                raw.size(),
            )
        };
        if size > MAX_NOTEBOOK_BYTES {
            return Err(LIMIT);
        }
        self.total_read = self.total_read.saturating_add(size);
        if self.total_read > MAX_TOTAL_NOTEBOOK_BYTES {
            return Err("The folder export exceeds the total import size limit.");
        }
        if stored
            && let Some(start) = start.and_then(|s| usize::try_from(s).ok())
            && let Some(data) = usize::try_from(size)
                .ok()
                .and_then(|n| self.bytes.get(start..start.checked_add(n)?))
        {
            return Ok(std::borrow::Cow::Borrowed(data));
        }
        let member = zip.by_index(index).map_err(|_| INVALID)?;
        let mut data = Vec::new();
        member
            .take(size + 1)
            .read_to_end(&mut data)
            .map_err(|_| INVALID)?;
        if data.len() as u64 != size {
            return Err(INVALID);
        }
        Ok(std::borrow::Cow::Owned(data))
    }

    /// Ends the import (also after cancellation: unprocessed notebooks are not added).
    #[must_use]
    pub fn finish(self) -> PreparedArchiveImport {
        self.prepared
    }
}

/// Title for a notebook file name, without its extension.
pub(crate) fn notebook_title(file: &str) -> String {
    let name = normalize_name(file.rsplit(['/', '\\']).next().unwrap_or(file));
    let stem = name
        .rsplit_once('.')
        .filter(|(stem, ext)| {
            !stem.is_empty()
                && (ext.eq_ignore_ascii_case(NOTEBOOK_EXTENSION) || ext.eq_ignore_ascii_case("zip"))
        })
        .map_or(name.as_str(), |(stem, _)| stem);
    sanitize_notebook_title(stem)
}

struct FolderScan {
    entries: Vec<Entry>,
    folders: Vec<FolderPlan>,
    ignored: usize,
    flattened: usize,
}

fn scan_folder(bytes: &[u8]) -> Result<FolderScan, String> {
    let corrupt = || "The folder export is damaged or not a valid ZIP file.".to_owned();
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| corrupt())?;
    if zip.len() > MAX_ENTRIES {
        return Err("The folder export contains too many files.".into());
    }
    let mut entries = Vec::new();
    let mut folders: Vec<FolderPlan> = Vec::new();
    let add_folder =
        |folders: &mut Vec<FolderPlan>, path: String, color: Option<Color>, explicit| {
            if path.is_empty() || folders.len() >= MAX_FOLDERS {
                return;
            }
            match folders
                .iter_mut()
                .find(|f| f.path.eq_ignore_ascii_case(&path))
            {
                Some(existing) => {
                    existing.color = existing.color.or(color);
                    existing.explicit |= explicit;
                }
                None => folders.push(FolderPlan {
                    path,
                    color,
                    explicit,
                }),
            }
        };
    let mut ignored = 0;
    let mut flattened = 0;
    let mut metadata = None;
    for index in 0..zip.len() {
        let file = zip.by_index_raw(index).map_err(|_| corrupt())?;
        let raw_name = match file.name() {
            Ok(name) => name.into_owned(),
            Err(_) => String::from_utf8_lossy(file.name_raw()).into_owned(),
        };
        if is_ignored(&raw_name) {
            continue;
        }
        let parts = components(&raw_name);
        let Some((last, parents)) = parts.split_last() else {
            continue;
        };
        if file.is_dir() {
            flattened += usize::from(!fits_library(&parts));
            add_folder(&mut folders, library_folder(&parts), None, true);
            continue;
        }
        if parents.is_empty() && last.eq_ignore_ascii_case(FOLDER_METADATA) {
            metadata = Some(index);
            continue;
        }
        if !has_notebook_extension(last) {
            ignored += 1;
            continue;
        }
        if entries.len() >= MAX_NOTEBOOKS {
            return Err("The folder export contains too many notebooks.".into());
        }
        flattened += usize::from(!fits_library(parents));
        let folder = library_folder(parents);
        add_folder(&mut folders, folder.clone(), None, false);
        entries.push(Entry {
            index: Some(index),
            folder,
            title: notebook_title(last),
        });
    }
    if let Some(index) = metadata {
        for (path, color) in read_metadata(&mut zip, index) {
            add_folder(&mut folders, path, color, true);
        }
    }
    // Keep the archive order stable but list parents before their children.
    folders.sort_by_key(|f| f.path.split('/').count());
    entries.sort_by(|a, b| {
        (a.folder.to_lowercase(), a.title.to_lowercase())
            .cmp(&(b.folder.to_lowercase(), b.title.to_lowercase()))
    });
    if entries.is_empty() && folders.is_empty() {
        return Err("This ZIP file does not contain notebooks that PaperCraft can import.".into());
    }
    Ok(FolderScan {
        entries,
        folders,
        ignored,
        flattened,
    })
}

/// Reads folder paths and colors from the export metadata. Unknown fields are ignored and
/// a damaged file only loses the colors, never the notebooks.
fn read_metadata(
    zip: &mut zip::ZipArchive<Cursor<&[u8]>>,
    index: usize,
) -> Vec<(String, Option<Color>)> {
    let Ok(file) = zip.by_index(index) else {
        return Vec::new();
    };
    let mut raw = Vec::new();
    if file.take(MAX_METADATA_BYTES).read_to_end(&mut raw).is_err() {
        return Vec::new();
    }
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&raw) else {
        return Vec::new();
    };
    let Some(items) = value.get("items").and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .take(MAX_FOLDERS)
        .filter_map(|item| {
            let path = item.get("path")?.as_str()?;
            let color = item
                .get("color")
                .and_then(serde_json::Value::as_str)
                .and_then(folder_color);
            let folder = library_folder(&components(path));
            (!folder.is_empty()).then_some((folder, color))
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_decomposed_names_and_maps_colors() {
        assert_eq!(normalize_name("I U\u{308}bungen"), "I Übungen");
        assert_eq!(
            notebook_title("A/B/I U\u{308}bungen.goodnotes"),
            "I Übungen"
        );
        assert_eq!(notebook_title("v1.2 Notes"), "v1.2 Notes");
        assert_eq!(folder_color("blue"), Color::from_hex("#2563EB"));
        assert_eq!(folder_color("none"), None);
        assert_eq!(components("../a/./b\\c/"), ["a", "b", "c"]);
        assert!(is_ignored("__MACOSX/a/._b.goodnotes"));
        assert!(is_ignored("a/.DS_Store"));
        assert!(!is_ignored("a/b.goodnotes"));
    }

    #[test]
    fn deep_folders_are_capped_at_the_library_depth() {
        let parts: Vec<String> = (0..12).map(|i| format!("f{i}")).collect();
        assert_eq!(library_folder(&parts).split('/').count(), MAX_FOLDER_DEPTH);
    }
}
