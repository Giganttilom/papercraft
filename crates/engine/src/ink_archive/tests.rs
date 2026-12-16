use super::*;
use crate::Session;
use std::io::Write;
use zip::{ZipWriter, write::SimpleFileOptions};

fn varint(mut n: usize) -> Vec<u8> {
    let mut bytes = vec![];
    while n >= 128 {
        bytes.push(n as u8 | 128);
        n >>= 7;
    }
    bytes.push(n as u8);
    bytes
}

fn frame(data: &[u8]) -> Vec<u8> {
    [varint(data.len()), data.to_vec()].concat()
}
fn field(id: usize, data: &[u8]) -> Vec<u8> {
    [varint(id * 8 + 2), frame(data)].concat()
}

fn archive(notes: &[u8], events: &[u8]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let index = frame(&[field(1, b"a"), field(2, b"notes/a")].concat());
    for (name, data) in [
        ("index.notes.pb", index.as_slice()),
        ("index.events.pb", events),
        ("notes/a", notes),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn imports_editable_ink_and_skips_erased_strokes() {
    let mut tpl = b"tpl\0\0\0\0\0vuA(v)A(S(uu))A(S(uuuu))vA(f)\0\x02\0".to_vec();
    tpl.extend(3f32.to_le_bytes());
    tpl.extend([2, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0]);
    for x in [12f32, 15.] {
        tpl.extend(x.to_le_bytes());
    }
    tpl.extend(1u32.to_le_bytes());
    for x in [14f32, 18., 16., 21.] {
        tpl.extend(x.to_le_bytes());
    }
    tpl.extend([1, 0, 0, 0, 0, 0]);
    let size = (tpl.len() as u32).to_le_bytes();
    tpl[4..8].copy_from_slice(&size);
    let compressed = lz4_flex::block::compress(&tpl);
    let mut ink = b"bv41".to_vec();
    ink.extend(size);
    ink.extend((compressed.len() as u32).to_le_bytes());
    ink.extend(compressed);
    ink.extend(b"bv4$");
    let mut notes = Vec::new();
    for id in [b"x", b"y"] {
        notes.extend(frame(&field(
            7,
            &[field(1, id), field(2, &ink), vec![40, 1]].concat(),
        )));
    }
    notes.extend(frame(&[field(1, b"y"), vec![24, 1]].concat()));
    let bytes = archive(&notes, &[]);
    let mut session = Session::new(Document::new(100, 100));
    session
        .load_notebook_bytes(&bytes, Some("Physics.goodnotes"), false)
        .unwrap();
    assert_eq!(session.notebooks.len(), 2);
    let saved = papercraft_format::save_document_bytes(&session.doc).unwrap();
    let doc = papercraft_format::load_document_bytes(&saved).unwrap();
    assert_eq!(doc.title, "Physics");
    assert_eq!(doc.strokes.len(), 1);
    let stroke = &doc.strokes[0];
    assert_eq!(stroke.pen.kind, papercraft_doc::PenKind::Highlighter);
    assert_eq!(stroke.smoothed_points[0].x, 24.);
    assert_eq!(stroke.smoothed_points.last().unwrap().y, 42.);
}

#[test]
fn corrupt_import_preserves_session() {
    let mut session = Session::new(Document::new(100, 100));
    let original = session.doc.clone();
    for data in [
        b"PK\x03\x04".to_vec(),
        archive(&[0xff; 11], &[]),
        archive(&frame(&field(7, &field(2, b"bv41\xff\xff\xff\xff"))), &[]),
    ] {
        assert!(session.load_notebook_bytes(&data, None, true).is_err());
        assert!(Arc::ptr_eq(&session.doc, &original));
    }
}

#[test]
fn changing_paper_keeps_page_order() {
    let create = field(54, &[field(2, b"a"), field(4, &field(1, b"B"))].concat());
    let update = field(3, &[field(2, b"a"), field(3, &field(1, b"grid"))].concat());
    let data = [frame(&create), frame(&update)].concat();
    let history = events(&data).unwrap();
    let page = history.page("a").unwrap();
    assert_eq!(page.order, "B");
    assert_eq!(page.template, "grid");
}

#[test]
fn restores_image_placement_and_skips_deleted_image() {
    let id = b"12345678-1234-1234-1234-123456789ABC";
    let pair = |x: f32, y: f32| {
        [
            vec![13],
            x.to_le_bytes().to_vec(),
            vec![21],
            y.to_le_bytes().to_vec(),
        ]
        .concat()
    };
    let bounds = [field(1, &pair(9., 12.)), field(2, &pair(300., 200.))].concat();
    let payload = [field(1, id), field(2, &bounds), field(4, b"picture")].concat();
    let mut data = frame(&field(1, &payload));
    let mut page = NotebookPage::new(1200, 1600, PaperTemplate::Blank, PaperColor::PureWhite);
    let decode = |page: &mut NotebookPage, data: &[u8]| {
        ink::images(
            data,
            page,
            2.,
            |key| {
                assert_eq!(key, "picture");
                Ok(papercraft_raster::png_encode(1, 1, &[10, 20, 30, 255]).unwrap())
            },
            &mut ink::Budget::default(),
        )
        .unwrap()
    };
    assert!(!decode(&mut page, &data));
    let image = &page.images[0];
    assert_eq!(
        (image.x, image.y, image.width, image.height),
        (18., 24., 600., 400.)
    );
    data.extend(frame(&[field(1, id), vec![24, 1]].concat()));
    assert!(!decode(&mut page, &data));
    assert_eq!(page.images.len(), 1);
}

// ---------------------------------------------------------------------------
// Typed text and exported folders
// ---------------------------------------------------------------------------

use papercraft_color::Color;
use yrs::{Any, Doc, ReadTxn, Text, Transact, Xml, XmlFragment, XmlTextPrelim};

/// Builds a collaborative text update with a title, an edited body and a deleted paragraph.
fn typed_update(title: &str, body: &str) -> Vec<u8> {
    let doc = Doc::new();
    let content = doc.get_or_insert_xml_fragment("content");
    {
        let mut txn = doc.transact_mut();
        let t = content.push_back(&mut txn, XmlTextPrelim::new(title));
        t.insert_attribute(&mut txn, "type", "title");
        let b = content.push_back(&mut txn, XmlTextPrelim::new("draft"));
        b.insert_attribute(&mut txn, "type", "p");
        b.remove_range(&mut txn, 0, 5);
        b.insert(&mut txn, 0, body);
        b.format(&mut txn, 0, 4, [("italic".into(), Any::Bool(true))].into());
        content.push_back(&mut txn, XmlTextPrelim::new("removed paragraph"));
        content.remove_range(&mut txn, 2, 1);
    }
    doc.transact()
        .encode_state_as_update_v1(&yrs::StateVector::default())
}

fn text_record(id: &[u8], update: &[u8]) -> Vec<u8> {
    frame(&field(13, &[field(1, id), field(10, update)].concat()))
}

fn ink_record() -> Vec<u8> {
    let mut tpl = b"tpl\0\0\0\0\0vuA(v)A(S(uu))A(S(uuuu))vA(f)\0\x02\0".to_vec();
    tpl.extend(3f32.to_le_bytes());
    tpl.extend([1, 0, 0, 0, 0, 0, 1, 0, 0, 0]);
    for x in [12f32, 15.] {
        tpl.extend(x.to_le_bytes());
    }
    tpl.extend(0u32.to_le_bytes());
    let size = (tpl.len() as u32).to_le_bytes();
    tpl[4..8].copy_from_slice(&size);
    let mut ink = b"bv4-".to_vec();
    ink.extend(size);
    ink.extend(&tpl);
    ink.extend(b"bv4$");
    frame(&field(7, &[field(1, b"s"), field(2, &ink)].concat()))
}

fn zip_of(entries: &[(&str, Option<&[u8]>)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        match data {
            Some(data) => {
                zip.start_file(*name, SimpleFileOptions::default()).unwrap();
                zip.write_all(data).unwrap();
            }
            None => zip
                .add_directory(*name, SimpleFileOptions::default())
                .unwrap(),
        }
    }
    zip.finish().unwrap().into_inner()
}

fn typed_notebook(title: &str, body: &str) -> Vec<u8> {
    archive(&text_record(b"t", &typed_update(title, body)), &[])
}

#[test]
fn typed_text_becomes_editable_text_items_and_survives_save() {
    let mut notes = ink_record();
    notes.extend(text_record(
        b"t",
        &typed_update("Übungen", "Mechanik https://e.example/x"),
    ));
    // A deleted text element must not be imported.
    notes.extend(text_record(b"gone", &typed_update("Deleted", "old")));
    notes.extend(frame(&[field(1, b"gone"), vec![24, 1]].concat()));
    let mut session = Session::new(Document::new(100, 100));
    let result = session
        .load_notebook_bytes(&archive(&notes, &[]), Some("Mixed.goodnotes"), false)
        .unwrap();
    // The fixture has no paper templates; typed text itself must not add warnings.
    assert!(
        !result["unsupported"].to_string().contains("text"),
        "{result}"
    );
    let saved = papercraft_format::save_document_bytes(&session.doc).unwrap();
    let doc = papercraft_format::load_document_bytes(&saved).unwrap();
    let page = &doc.pages[0];
    assert_eq!(page.strokes.len(), 1, "handwriting kept next to typed text");
    let texts: Vec<_> = page.texts.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(texts, ["Übungen", "Mechanik https://e.example/x"]);
    assert!(page.texts[0].size > page.texts[1].size);
    assert!(page.texts[1].spans[0].italic);
    assert_eq!(
        page.texts[1].primary_link_url().as_deref(),
        Some("https://e.example/x")
    );
    assert!(page.texts[1].y > page.texts[0].y);
    assert!(page.texts.iter().all(|t| t.max_width.is_some()));
}

#[test]
fn corrupt_typed_text_is_reported_without_losing_the_page() {
    let mut notes = ink_record();
    notes.extend(text_record(b"t", b"\x05\xff\xff\xff\xff\xff"));
    let mut session = Session::new(Document::new(100, 100));
    let result = session
        .load_notebook_bytes(&archive(&notes, &[]), Some("Broken.goodnotes"), false)
        .unwrap();
    assert!(
        result["unsupported"]
            .to_string()
            .contains("1 typed text element could not be read"),
        "{result}"
    );
    assert_eq!(session.doc.pages[0].strokes.len(), 1);
}

#[test]
fn long_typed_documents_continue_on_matching_pages() {
    let body = vec!["Zeile mit etwas Text, die umbrochen werden muss."; 400].join("\n");
    let mut session = Session::new(Document::new(100, 100));
    session
        .load_notebook_bytes(
            &typed_notebook("Lang", &body),
            Some("Long.goodnotes"),
            false,
        )
        .unwrap();
    let doc = &session.doc;
    assert!(doc.pages.len() > 1);
    let total: usize = doc
        .pages
        .iter()
        .flat_map(|p| p.texts.iter())
        .map(|t| t.text.matches("Zeile").count())
        .sum();
    assert_eq!(total, 400, "no line is lost across pages");
    for page in &doc.pages {
        assert_eq!(
            (page.width, page.height),
            (doc.pages[0].width, doc.pages[0].height)
        );
        for text in &page.texts {
            assert!(text.y >= 0. && text.y < f64::from(page.height));
        }
    }
}

#[test]
fn folder_export_restores_nested_folders_colors_and_empty_folders() {
    let meta = br#"{"items":[{"path":"Uni","symbol":"none","color":"blue"},
        {"path":"Uni/Leer","color":"red"},{"path":"Uni/Semester 1/Physik","color":"green"}],
        "compatibilityVersion":1}"#;
    let hand = archive(&ink_record(), &[]);
    let typed = typed_notebook("Notizen", "Text");
    // Decomposed umlaut (U+0308) as written by some file systems.
    let decomposed = "Uni/Semester 1/Physik/U\u{308}bung.goodnotes";
    let deep = format!(
        "{}/Tief.goodnotes",
        (1..=10)
            .map(|i| format!("L{i}"))
            .collect::<Vec<_>>()
            .join("/")
    );
    let bytes = zip_of(&[
        (".goodnotesmeta", Some(meta)),
        ("Uni/", None),
        ("Uni/Leer/", None),
        ("Uni/Handschrift.goodnotes", Some(&hand)),
        ("Uni/Semester 1/Notizen.goodnotes", Some(&typed)),
        (decomposed, Some(&hand)),
        (&deep, Some(&hand)),
        ("Uni/readme.txt", Some(b"ignored")),
        ("__MACOSX/Uni/._Handschrift.goodnotes", Some(b"junk")),
        ("Uni/.DS_Store", Some(b"junk")),
    ]);
    assert_eq!(archive_kind(&bytes), NotebookArchiveKind::Folder);
    let mut session = Session::new(Document::new(100, 100));
    let before = session.notebooks.len();
    let result = session
        .load_notebook_bytes(&bytes, Some("Uni.zip"), false)
        .unwrap();
    assert_eq!(result["notebooksImported"], 4, "{result}");
    assert_eq!(result["ignoredFiles"], 1);
    assert!(result["failed"].as_array().unwrap().is_empty());
    let imported: Vec<_> = session.notebooks[before..]
        .iter()
        .map(|nb| (nb.folder_path.as_str(), nb.title.as_str()))
        .collect();
    assert!(imported.contains(&("Uni", "Handschrift")));
    assert!(imported.contains(&("Uni/Semester 1", "Notizen")));
    assert!(imported.contains(&("Uni/Semester 1/Physik", "Übung")));
    let deep_folder = (1..=8)
        .map(|i| format!("L{i}"))
        .collect::<Vec<_>>()
        .join("/");
    assert!(imported.contains(&(deep_folder.as_str(), "Tief")));
    assert!(
        result["unsupported"]
            .to_string()
            .contains("deeper than 8 levels")
    );
    let folders = &session.prefs.library_folders;
    for path in ["Uni", "Uni/Leer", "Uni/Semester 1", "Uni/Semester 1/Physik"] {
        assert!(folders.iter().any(|f| f == path), "{path} in {folders:?}");
    }
    let blue = Color::from_hex("#2563EB");
    assert_eq!(session.prefs.folder_color("Uni"), blue);
    assert_eq!(
        session.prefs.folder_color("Uni/Leer"),
        Color::from_hex("#DC2626")
    );
    assert_eq!(
        session.prefs.folder_color("Uni/Semester 1/Physik"),
        Color::from_hex("#16A34A")
    );
    let typed = session.notebooks[before..]
        .iter()
        .find(|nb| nb.title == "Notizen")
        .unwrap();
    assert_eq!(typed.pages[0].texts[0].text, "Notizen");
}

#[test]
fn repeated_folder_import_keeps_existing_notebooks_and_numbers_duplicates() {
    let hand = archive(&ink_record(), &[]);
    let bytes = zip_of(&[
        ("Kurs/Skript.goodnotes", Some(&hand)),
        ("Kurs/skript.goodnotes", Some(&hand)),
    ]);
    let mut session = Session::new(Document::new(100, 100));
    let before = session.notebooks.len();
    session
        .load_notebook_bytes(&bytes, Some("Kurs.zip"), false)
        .unwrap();
    let ids: Vec<_> = session.notebooks.iter().map(|nb| nb.id.clone()).collect();
    session
        .prefs
        .set_folder_color("Kurs", Color::from_hex("#7C3AED"));
    let result = session
        .load_notebook_bytes(&bytes, Some("Kurs.zip"), false)
        .unwrap();
    assert_eq!(result["foldersCreated"], 0);
    let titles: Vec<_> = session.notebooks[before..]
        .iter()
        .map(|nb| nb.title.as_str())
        .collect();
    assert_eq!(titles, ["Skript", "skript (2)", "Skript (3)", "skript (4)"]);
    assert!(
        ids.iter()
            .all(|id| session.notebooks.iter().any(|nb| &nb.id == id))
    );
    let unique: std::collections::HashSet<_> = session.notebooks.iter().map(|nb| &nb.id).collect();
    assert_eq!(unique.len(), session.notebooks.len());
    assert_eq!(
        session.prefs.folder_color("Kurs"),
        Color::from_hex("#7C3AED"),
        "the user's folder color is kept"
    );
}

#[test]
fn damaged_notebook_in_a_folder_does_not_stop_the_others() {
    let hand = archive(&ink_record(), &[]);
    let bytes = zip_of(&[
        ("Mappe/Gut.goodnotes", Some(&hand)),
        ("Mappe/Kaputt.goodnotes", Some(b"PK\x03\x04 not a notebook")),
    ]);
    let mut session = Session::new(Document::new(100, 100));
    let result = session
        .load_notebook_bytes(&bytes, Some("Mappe.zip"), false)
        .unwrap();
    assert_eq!(result["notebooksImported"], 1);
    assert_eq!(result["failed"][0]["notebook"], "Kaputt");
    assert!(
        session
            .last_export_status
            .as_deref()
            .unwrap()
            .contains("could not be imported")
    );
}

#[test]
fn unrelated_and_hostile_archives_are_rejected_without_changes() {
    let mut session = Session::new(Document::new(100, 100));
    let original = session.notebooks.len();
    let unrelated = zip_of(&[("photo.jpg", Some(b"jpeg")), ("docs/", None)]);
    assert_eq!(archive_kind(&unrelated), NotebookArchiveKind::Other);
    assert!(
        session
            .load_notebook_bytes(&unrelated, Some("x.zip"), false)
            .is_err()
    );
    // Only junk and a broken notebook: nothing to import.
    let broken = zip_of(&[
        ("__MACOSX/a.goodnotes", Some(b"junk")),
        ("a.goodnotes", Some(b"not a zip")),
    ]);
    assert!(
        session
            .load_notebook_bytes(&broken, Some("b.zip"), false)
            .is_err()
    );
    // Highly compressible oversized member (zip bomb shape) is refused by size.
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let deflate = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .large_file(true);
    zip.start_file("Bomb/Big.goodnotes", deflate).unwrap();
    let chunk = vec![0u8; 1 << 20];
    for _ in 0..257 {
        zip.write_all(&chunk).unwrap();
    }
    let bomb = zip.finish().unwrap().into_inner();
    assert!(bomb.len() < 4 << 20);
    let err = session
        .load_notebook_bytes(&bomb, Some("bomb.zip"), false)
        .unwrap_err()
        .to_string();
    assert!(err.contains("size limit"), "{err}");
    // Traversal segments never escape: they only name library folders.
    let hand = archive(&ink_record(), &[]);
    let traversal = zip_of(&[("../../etc/Notes.goodnotes", Some(&hand))]);
    session
        .load_notebook_bytes(&traversal, Some("t.zip"), false)
        .unwrap();
    assert_eq!(session.notebooks.last().unwrap().folder_path, "etc");
    assert_eq!(session.notebooks.len(), original + 1);
}

#[test]
fn incremental_import_can_be_cancelled_before_anything_is_added() {
    let hand = archive(&ink_record(), &[]);
    let bytes = zip_of(&[
        ("A/One.goodnotes", Some(&hand)),
        ("A/Two.goodnotes", Some(&hand)),
        ("A/Three.goodnotes", Some(&hand)),
    ]);
    let mut job = ArchiveImport::open(bytes, Some("A.zip")).unwrap();
    assert_eq!((job.total(), job.completed()), (3, 0));
    assert_eq!(job.current_title(), Some("One"));
    assert!(!job.step());
    assert_eq!(job.completed(), 1);
    // Cancelling simply drops the job: the session never saw it.
    drop(job);
    let session = Session::new(Document::new(100, 100));
    assert!(session.notebooks.iter().all(|nb| nb.folder_path.is_empty()));
}
