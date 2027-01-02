//! Adds ink to existing pages and appends labeled answer pages.

use std::fmt::Write as _;

use lopdf::{Document, Object, ObjectId, Stream, dictionary};

use super::layout::{PageLayout, array, dict, inherited, rotation, visible_rect};
use super::pen::{self, PenFonts};

const MARGIN: f64 = 54.0;
const MAX_ANSWER_PAGES: usize = 60;

/// Adds `ink` on top of a page without disturbing what is already there.
///
/// Returns `false` when the page's structure does not allow it.
pub(super) fn add_ink(
    doc: &mut Document,
    page_id: ObjectId,
    layout: &PageLayout,
    fonts: &PenFonts,
    ink: &str,
) -> bool {
    let Ok(page) = doc.get_dictionary(page_id) else {
        return false;
    };
    let mut contents: Vec<Object> = match page.get(b"Contents") {
        Ok(Object::Reference(id)) => match doc.get_object(*id) {
            Ok(Object::Array(items)) => items.clone(),
            Ok(Object::Stream(_)) => vec![Object::Reference(*id)],
            _ => return false,
        },
        Ok(Object::Array(items)) => items.clone(),
        _ => return false,
    };
    // Resources may be shared with other pages, so this page gets its own copy.
    let mut resources = inherited(doc, page_id, b"Resources")
        .and_then(|r| r.as_dict().ok())
        .cloned()
        .unwrap_or_default();
    let mut font_dict = resources
        .get(b"Font")
        .ok()
        .and_then(|f| dict(doc, f))
        .cloned()
        .unwrap_or_default();
    fonts.register(&mut font_dict);
    resources.set("Font", font_dict);

    // Whatever the page does to the graphics state must end before the ink starts.
    let guards = usize::try_from(layout.underflow).unwrap_or(0) + 1;
    let closing = usize::try_from(layout.open_states + layout.underflow).unwrap_or(0) + 1;
    let before = doc.add_object(Stream::new(
        dictionary! {},
        "q ".repeat(guards).into_bytes(),
    ));
    let after = format!("\n{}\nq\n{ink}Q\n", "Q ".repeat(closing));
    let after = doc.add_object(Stream::new(dictionary! {}, after.into_bytes()));
    contents.insert(0, before.into());
    contents.push(after.into());
    let Ok(page) = doc.get_dictionary_mut(page_id) else {
        return false;
    };
    page.set("Contents", contents);
    page.set("Resources", resources);
    true
}

/// One answer on an answer page.
pub(super) struct Entry {
    pub(super) heading: String,
    pub(super) question: String,
    pub(super) answer: String,
}

/// Appends pages listing `entries`. Returns the number of pages added and of entries that
/// did not fit under the page limit.
pub(super) fn append_answer_pages(
    doc: &mut Document,
    page_ids: &[ObjectId],
    fonts: &PenFonts,
    headers: &[(&str, &str)],
    entries: &[Entry],
) -> Option<(usize, usize)> {
    let first = *page_ids.first()?;
    let shape = visible_rect(doc, first);
    let (mut width, mut height) = (shape.width(), shape.height());
    if matches!(rotation(doc, first), 90 | 270) {
        std::mem::swap(&mut width, &mut height);
    }
    if !(300.0..=2000.0).contains(&width) || !(300.0..=3000.0).contains(&height) {
        (width, height) = (612.0, 792.0);
    }
    let room = width - MARGIN * 2.0;
    let mut pages: Vec<String> = Vec::new();
    let mut y = 0.0;
    let mut put = |text: &str, size: f64, indent: f64, color: &str| -> bool {
        for line in pen::wrap(text, size, &[room - indent]) {
            if pages.is_empty() || y - size * 1.35 < MARGIN {
                if pages.len() >= MAX_ANSWER_PAGES {
                    return false;
                }
                let mut page = String::new();
                let note = "Added by homeworky. Not part of the original worksheet.";
                page.push_str("0.35 g\n");
                pen::show_at(&mut page, note, 8.0, MARGIN, 30.0);
                y = height - MARGIN;
                pages.push(page);
            }
            y -= size * 1.35;
            if let Some(page) = pages.last_mut() {
                let _ = writeln!(page, "{color}");
                pen::show_at(page, &line, size, MARGIN + indent, y);
            }
        }
        y -= size * 0.35;
        true
    };
    put("Answer pages", 18.0, 0.0, "0 g");
    put(
        "These answers could not be written on the worksheet itself. Copy each one to its question.",
        10.0,
        0.0,
        "0.35 g",
    );
    for (label, value) in headers {
        put(&format!("{label}: {value}"), 11.0, 0.0, "0 g");
    }
    let mut left_out = 0;
    for entry in entries {
        let shown = put(" ", 6.0, 0.0, "0 g")
            && put(&entry.heading, 13.0, 0.0, "0 g")
            && put(&entry.question, 10.0, 0.0, "0.35 g")
            && put(&entry.answer, 12.0, 12.0, "0.05 0.15 0.55 rg");
        left_out += usize::from(!shown);
    }

    let root_id = doc
        .catalog()
        .ok()?
        .get(b"Pages")
        .ok()?
        .as_reference()
        .ok()?;
    let tree = doc.get_dictionary(root_id).ok()?;
    let mut kids = array(doc, tree.get(b"Kids").ok()?)?.to_vec();
    let count = tree.get_deref(b"Count", doc).ok()?.as_i64().ok()?;
    let added = pages.len();
    for content in pages {
        let content = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
        let size: Vec<Object> = vec![0.into(), 0.into(), width.into(), height.into()];
        let page = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => root_id,
            "MediaBox" => size.clone(),
            "CropBox" => size,
            "Rotate" => 0,
            "Resources" => fonts.resources(),
            "Contents" => content,
        });
        kids.push(page.into());
    }
    let tree = doc.get_dictionary_mut(root_id).ok()?;
    tree.set("Kids", kids);
    tree.set("Count", count + i64::try_from(added).ok()?);
    Some((added, left_out))
}
