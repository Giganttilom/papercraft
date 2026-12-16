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
