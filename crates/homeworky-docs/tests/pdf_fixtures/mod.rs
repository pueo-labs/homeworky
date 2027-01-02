//! Small worksheets and forms built in code, one per kind of homework.

use std::fmt::Write as _;
use std::path::Path;

use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};

/// Builds a PDF page by page.
pub struct Sheet {
    pub doc: Document,
    pages_id: ObjectId,
    pub pages: Vec<ObjectId>,
    content: Vec<String>,
    annots: Vec<Vec<Object>>,
    pub fields: Vec<Object>,
    pub acro: Dictionary,
    /// Drawings that the pages can use, by name.
    pub drawings: Dictionary,
}

impl Sheet {
    pub fn new() -> Self {
        let mut doc = Document::new();
        doc.version = "1.7".into();
        let pages_id = doc.new_object_id();
        Self {
            doc,
            pages_id,
            pages: Vec::new(),
            content: Vec::new(),
            annots: Vec::new(),
            fields: Vec::new(),
            acro: dictionary! { "DA" => Object::string_literal("/Helv 0 Tf 0 g") },
            drawings: Dictionary::new(),
        }
    }

    pub fn page(&mut self) -> &mut Self {
        let id = self.doc.new_object_id();
        self.pages.push(id);
        self.content.push(String::new());
        self.annots.push(Vec::new());
        self
    }

    pub fn draw(&mut self, operators: &str) -> &mut Self {
        let page = self.content.last_mut().expect("page");
        let _ = writeln!(page, "{operators}");
        self
    }

    pub fn text(&mut self, x: i32, y: i32, size: i32, text: &str) -> &mut Self {
        let text = text.replace('(', "\\(").replace(')', "\\)");
        self.draw(&format!("BT /F1 {size} Tf {x} {y} Td ({text}) Tj ET"))
    }

    /// Adds a box to the current page. `extra` holds the field's own keys.
    pub fn widget(&mut self, rect: [i32; 4], extra: Dictionary) -> ObjectId {
        let mut dict = dictionary! {
            "Type" => "Annot",
            "Subtype" => "Widget",
            "Rect" => rect.map(Object::from).to_vec(),
            "F" => 4,
            "P" => *self.pages.last().expect("page"),
            "MK" => dictionary! { "BC" => vec![0.5.into()] },
        };
        for (key, value) in extra {
            dict.set(key, value);
        }
        let id = self.doc.add_object(dict);
        self.annots.last_mut().expect("page").push(id.into());
        id
    }

    /// Adds a box that is a top-level field of its own.
    pub fn field(&mut self, rect: [i32; 4], name: &str, extra: Dictionary) -> ObjectId {
        let mut dict = dictionary! { "T" => Object::string_literal(name) };
        for (key, value) in extra {
            dict.set(key, value);
        }
        let id = self.widget(rect, dict);
        self.fields.push(id.into());
        id
    }

    pub fn text_field(&mut self, rect: [i32; 4], name: &str) -> ObjectId {
        self.field(rect, name, dictionary! { "FT" => "Tx" })
    }

    /// On and off looks for a button whose "on" name is `state`.
    pub fn button_look(&mut self, state: &str) -> Dictionary {
        let mut looks = Dictionary::new();
        for (name, mark) in [
            (
                state,
                "0.5 G 0.5 0.5 11 11 re S 0 G 2 w 2 2 m 10 10 l 2 10 m 10 2 l S",
            ),
            ("Off", "0.5 G 0.5 0.5 11 11 re S"),
        ] {
            let stream = self.doc.add_object(Stream::new(
                dictionary! {
                    "Type" => "XObject",
                    "Subtype" => "Form",
                    "BBox" => vec![0.into(), 0.into(), 12.into(), 12.into()],
                },
                mark.as_bytes().to_vec(),
            ));
            looks.set(name, stream);
        }
        dictionary! { "N" => looks }
    }

    pub fn finish(&mut self) -> &mut Document {
        let font = self.doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
            "Encoding" => "WinAnsiEncoding",
        });
        for ((id, content), annots) in self.pages.iter().zip(&self.content).zip(&self.annots) {
            let content = self
                .doc
                .add_object(Stream::new(dictionary! {}, content.clone().into_bytes()));
            let mut page = dictionary! {
                "Type" => "Page", "Parent" => self.pages_id, "Contents" => content,
            };
            if !annots.is_empty() {
                page.set("Annots", annots.clone());
            }
            self.doc.objects.insert(*id, page.into());
        }
        // Size and fonts sit on the parent, as many real files have them.
        let kids: Vec<Object> = self.pages.iter().map(|id| (*id).into()).collect();
        let pages = dictionary! {
            "Type" => "Pages",
            "Count" => i64::try_from(kids.len()).expect("count"),
            "Kids" => kids,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Resources" => dictionary! {
                "Font" => dictionary! { "F1" => font }, "XObject" => self.drawings.clone(),
            },
        };
        self.doc.objects.insert(self.pages_id, pages.into());
        let mut catalog = dictionary! { "Type" => "Catalog", "Pages" => self.pages_id };
        if !self.fields.is_empty() {
            self.acro.set("Fields", self.fields.clone());
            self.acro.set(
                "DR",
                dictionary! { "Font" => dictionary! { "Helv" => font } },
            );
            let acro = self.doc.add_object(self.acro.clone());
            catalog.set("AcroForm", acro);
        }
        let catalog = self.doc.add_object(catalog);
        self.doc.trailer.set("Root", catalog);
        &mut self.doc
    }

    pub fn save(&mut self, path: &Path) {
        self.finish().save(path).expect("save fixture");
    }
}

/// Big letters, counting, a choice to circle and an answer box. No form fields.
pub fn kindergarten() -> Sheet {
    let mut s = Sheet::new();
    s.page()
        .text(72, 720, 24, "Counting Worksheet")
        .text(72, 680, 18, "Name: ______________   Date: __________")
        .text(72, 620, 20, "1. How many suns do you see? ______");
    for x in [100, 160, 220, 280] {
        s.draw(&format!("1 0.8 0.2 rg {x} 560 36 36 re f 0 g"));
    }
    s.text(72, 500, 20, "2. Which one is an animal?")
        .text(100, 470, 20, "A) rock   B) duck   C) chair")
        .text(72, 400, 20, "3. Write the number after 9.")
        .draw("0 G 1.5 w 100 330 80 50 re S")
        .text(72, 270, 20, "4. Fill in: 2, 4, ____, 8, ____")
        .text(72, 200, 20, "5. Draw your family.");
    s.draw("0 G 1 w 72 60 468 120 re S");
    s
}

/// A quiz whose boxes have unhelpful names, so their position has to be used.
pub fn math_quiz() -> Sheet {
    let mut s = Sheet::new();
    s.page()
        .text(72, 730, 16, "Algebra Quiz")
        .text(72, 700, 12, "Name:")
        .text(330, 700, 12, "Date:");
    s.text_field([110, 694, 300, 714], "Text1");
    s.text_field([365, 694, 500, 714], "Text2");
    let questions = [
        "1. Solve 2x + 3 = 11.",
        "2. Simplify x^2 * x^2.",
        "3. Which x satisfy x + 2 > 5?",
        "4. What is the area of a circle with radius 1?",
    ];
    for (i, question) in (0..).zip(questions) {
        let y = 650 - i * 70;
        s.text(72, y, 12, question);
        s.field(
            [90, y - 32, 320, y - 10],
            &format!("Text{}", i + 3),
            dictionary! { "FT" => "Tx", "Q" => i % 3, "DA" => Object::string_literal("/Helv 12 Tf 0 0 0.6 rg") },
        );
    }
    s.text(400, 100, 12, "Score:");
    s.text_field([440, 94, 500, 114], "Text7");
    s
}

/// Three pages with nested names and attributes set on parents.
pub fn multi_page_form() -> Sheet {
    let mut s = Sheet::new();
    s.page()
        .text(72, 730, 16, "Reading Log")
        .text(72, 690, 12, "Student name");
    let name = s.widget(
        [160, 684, 400, 704],
        dictionary! { "T" => Object::string_literal("student_name") },
    );
    s.text(72, 640, 12, "1. Who is the main character?");
    let q1 = s.widget(
        [72, 606, 400, 628],
        dictionary! { "T" => Object::string_literal("q1") },
    );
    s.page()
        .text(72, 730, 12, "2. Describe the setting in your own words.");
    let q2 = s.widget(
        [72, 560, 540, 715],
        dictionary! { "T" => Object::string_literal("q2"), "Ff" => 1 << 12 },
    );
    s.text(72, 520, 12, "3. What kind of book is it?");
    let q3 = s.field(
        [72, 490, 260, 510],
        "q3",
        dictionary! {
            "FT" => "Ch", "Ff" => 1 << 17, "TU" => Object::string_literal("Kind of book"),
            "Opt" => vec![
                Object::Array(vec![Object::string_literal("f"), Object::string_literal("Fiction")]),
                Object::Array(vec![Object::string_literal("n"), Object::string_literal("Nonfiction")]),
            ],
        },
    );
    s.page().text(72, 730, 12, "4. Which animals are in it?");
    s.field(
        [72, 650, 260, 715],
        "q4",
        dictionary! {
            "FT" => "Ch", "Ff" => 1 << 21,
            "Opt" => ["Fox", "Owl", "Bear", "Wolf"].map(Object::string_literal).to_vec(),
        },
    );
    s.text(72, 600, 12, "5. Would you read it again? Why?");
    s.text_field([72, 560, 130, 580], "q5");
    // The text fields hang below two levels of parents that set the type and the font.
    let page_one = s.doc.new_object_id();
    let root = s.doc.add_object(dictionary! {
        "T" => Object::string_literal("log"),
        "FT" => "Tx",
        "DA" => Object::string_literal("/Helv 11 Tf 0.5 0 0 rg"),
        "Kids" => vec![page_one.into(), q2.into()],
    });
    s.doc.objects.insert(
        page_one,
        dictionary! {
            "T" => Object::string_literal("page1"), "Parent" => root,
            "Kids" => vec![name.into(), q1.into()],
        }
        .into(),
    );
    for (id, parent) in [(name, page_one), (q1, page_one), (q2, root)] {
        s.doc
            .get_dictionary_mut(id)
            .expect("widget")
            .set("Parent", parent);
    }
    s.fields.push(root.into());
    let _ = q3;
    s
}

/// Radio buttons with meaningless internal names, and checkboxes.
pub fn choices_form() -> Sheet {
    let mut s = Sheet::new();
    s.page().text(72, 730, 16, "Science Check").text(
        72,
        690,
        12,
        "1. Which planet is closest to the Sun?",
    );
    let group = s.doc.new_object_id();
    let mut kids = Vec::new();
    for (i, label) in (0..).zip(["Venus", "Mercury", "Mars"]) {
        let x = 90 + i * 120;
        let look = s.button_look(&i.to_string());
        kids.push(Object::from(s.widget(
            [x, 660, x + 12, 672],
            dictionary! { "Parent" => group, "AP" => look, "AS" => "Off" },
        )));
        s.text(x + 18, 662, 12, label);
    }
    s.doc.objects.insert(
        group,
        dictionary! {
            "FT" => "Btn", "Ff" => 1 << 15, "T" => Object::string_literal("Group1"), "Kids" => kids,
        }
        .into(),
    );
    s.fields.push(group.into());
    s.text(72, 610, 12, "2. Check everything that is alive.");
    for (i, label) in (0..).zip(["Tree", "Rock", "Cat", "Cloud"]) {
        let y = 585 - i * 20;
        let look = s.button_look("Yes");
        s.field(
            [90, y, 102, y + 12],
            &format!("Check Box{}", i + 1),
            dictionary! { "FT" => "Btn", "AP" => look, "AS" => "Off" },
        );
        s.text(110, y + 2, 12, label);
    }
    s.text(
        72,
        480,
        12,
        "3. Water boils at 100 C at sea level. True or false?",
    );
    let group = s.doc.new_object_id();
    let mut kids = Vec::new();
    for (i, label) in (0..).zip(["True", "False"]) {
        let x = 90 + i * 120;
        // These buttons come without any look of their own.
        kids.push(Object::from(
            s.widget([x, 450, x + 12, 462], dictionary! { "Parent" => group }),
        ));
        s.text(x + 18, 452, 12, label);
    }
    s.doc.objects.insert(
        group,
        dictionary! {
            "FT" => "Btn", "Ff" => 1 << 15, "T" => Object::string_literal("q3"), "Kids" => kids,
        }
        .into(),
    );
    s.fields.push(group.into());
    s.text(72, 400, 12, "4. Did you work alone?");
    let look = s.button_look("On");
    s.field(
        [90, 375, 102, 387],
        "q4",
        dictionary! { "FT" => "Btn", "AP" => look, "AS" => "Off" },
    );
    s
}

/// Two columns, writing lines, free space and one question with no room. No form fields.
pub fn history_sheet() -> Sheet {
    let mut s = Sheet::new();
    s.page()
        .text(60, 740, 15, "History Review")
        .text(60, 712, 11, "Name")
        .draw("0 G 0.7 w 95 710 m 280 710 l S")
        .text(60, 670, 11, "1. When did World War II end?")
        .draw("60 640 m 280 640 l S")
        .text(60, 600, 11, "2. Explain why cities grew.")
        .draw("60 576 m 280 576 l S 60 552 m 280 552 l S 60 528 m 280 528 l S")
        .text(60, 480, 11, "3. Name one cause of the war.")
        .text(330, 670, 11, "4. Who wrote the letter?")
        .text(330, 600, 11, "5. Define treaty.")
        .text(330, 585, 11, "6. Define alliance.")
        .text(330, 480, 11, "7. Compare both maps in detail.")
        .text(330, 430, 11, "Teacher notes");
    s
}
