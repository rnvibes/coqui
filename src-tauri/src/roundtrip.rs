//! A fixed-seed model test of the vault: a long run of random saves, renames and deletes, checked against what
//! was saved, and the whole vault written to an encrypted file and read back must be the same vault.

use std::collections::HashMap;

use rusqlite::Connection;

use crate::note::{list_notes_in, load_note, remove_note, write_note_refreshing, FieldIn, NoteIn, NoteOut};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

const TITLES: &[&str] = &["Alpha", "Béta", "日本語", "a b", "C# notes", "100%", "_x_", "Dose table", "Berserk", "😀 party", "", "  padded  "];
const TAGS: &[&str] = &["anime", "Drugs", "日本", "a b", "x%y", "😀"];
const FIELDS: &[&str] = &["year", "dose", "status", "ほん"];
const PIECES: &[&str] = &[
    "plain words ", "**bold** ", "_it_ ", "\n\n", "# Heading\n", "- item\n", "1. one\n", "- [ ] task\n", "| a | b |\n|---|---|\n| 1 | 2 |\n", "&darr; ", "x -> y ",
    "<link to=\"Alpha\"/> ", "[[Béta]] ", "[[the label|Dose table]] ", "<view note=\"a b\"/>\n\n", "<link to=\"Gone\"/> ", "<link to=\"日本語\">jp</link> ",
    "<input bind=\"dose\"/> ", "<view note=\"Berserk\" field=\"year\"/> ", "`code` ", "<code>raw <b></code>\n", "é😀 ", "<script>(+ 1 2)</script>\n",
];

fn has_links(content: &str) -> bool {
    ["[[", "<link", "<input", "<view", "<script", "<image"].iter().any(|p| content.contains(p))
}

type Edges = Vec<(String, String, Option<String>)>;
type Snapshot = Vec<(NoteOut, Edges, Option<Vec<u8>>)>;

fn snapshot(conn: &Connection) -> Snapshot {
    let mut all = Vec::new();
    for r in list_notes_in(conn).unwrap() {
        let note = load_note(conn, &r.id).unwrap().unwrap();
        let edges = conn
            .prepare("SELECT kind, written, dst_id FROM note_edge WHERE src_id = ?1 ORDER BY ord, kind, written")
            .unwrap()
            .query_map([&r.id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let data: Option<Vec<u8>> = conn.query_row("SELECT data FROM notes WHERE id = ?1", [&r.id], |row| row.get(0)).unwrap();
        all.push((note, edges, data));
    }
    all.sort_by(|a, b| a.0.id.cmp(&b.0.id));
    all
}

fn same(a: &Snapshot, b: &Snapshot, what: &str) {
    assert_eq!(a.len(), b.len(), "{what}: the number of notes");
    for (x, y) in a.iter().zip(b) {
        assert_eq!(format!("{:?}", x.0), format!("{:?}", y.0), "{what}: note {}", x.0.id);
        assert_eq!(x.1, y.1, "{what}: edges of {}", x.0.id);
        assert_eq!(x.2, y.2, "{what}: the image bytes of {}", x.0.id);
    }
}

fn run(seed: u64) {
    let mut rng = Rng(seed);
    let conn = crate::db::open_scratch().unwrap();
    let dir = std::env::temp_dir().join(format!("coqui-roundtrip-{}-{seed}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ids: Vec<String> = (0..8).map(|i| format!("note-{seed}-{i}")).collect();
    let mut saved: HashMap<String, (String, String, Vec<String>, Vec<(String, String)>)> = HashMap::new();

    for step in 0..250 {
        let id = rng.pick(&ids).clone();
        if rng.below(9) == 0 {
            // a note with an image of a file in it, and the image brought into the vault
            let n = rng.below(3);
            let file = dir.join(format!("img{n}.png"));
            std::fs::write(&file, format!("image bytes {n} \u{0}\u{1}\u{ff}").as_bytes()).unwrap();
            let content = format!("pic <image path=\"{}\"/> end", file.display());
            let note = NoteIn { id: id.clone(), title: String::new(), content: content.clone(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields: vec![] };
            if let Ok(first) = write_note_refreshing(&conn, &note) {
                let at = content.find("<image").unwrap();
                let done = crate::import::import_image_in(&conn, &id, at, crate::import::MAX_IMAGE_BYTES).unwrap_or_else(|e| panic!("step {step}: importing: {e}"));
                assert!(done.content.contains("<image note=\"img"), "step {step}: {}", done.content);
                saved.insert(id.clone(), (first.title.clone(), done.content, vec![], vec![]));
            }
        } else if rng.below(6) == 0 {
            let had = saved.remove(&id).is_some();
            // (an image note made by an import is not in the model, and is not among the ids)
            assert_eq!(remove_note(&conn, &id).is_ok(), had, "step {step}: deleting {id}");
        } else {
            let title = rng.pick(TITLES).to_string();
            let content: String = (0..rng.below(8)).map(|_| *rng.pick(PIECES)).collect();
            let mut tags: Vec<String> = (0..rng.below(4)).map(|_| rng.pick(TAGS).to_string()).collect();
            tags.sort();
            tags.dedup();
            let mut fields: Vec<(String, String)> = (0..rng.below(3)).map(|_| (rng.pick(FIELDS).to_string(), rng.pick(PIECES).to_string())).collect();
            fields.sort();
            fields.dedup_by(|a, b| a.0 == b.0);
            let note = NoteIn {
                id: id.clone(),
                title: title.clone(),
                content: content.clone(),
                content_type: crate::content_type::NOTE.into(),
                tags: tags.clone(),
                fields: fields.iter().map(|(n, t)| FieldIn { name: n.clone(), text: t.clone() }).collect(),
            };
            match write_note_refreshing(&conn, &note) {
                Ok(done) => {
                    // a tag is a note's title: renaming a note renames it as a tag on the other notes. A note saved with no
                    // title is given one (a note that has a title cannot be blanked), so it is the title it came back with
                    let new = done.title.clone();
                    let old = saved.get(&id).map(|s| s.0.clone()).filter(|o| !o.is_empty() && *o != new);
                    if let (Some(old), false) = (old, new.is_empty()) {
                        for (other, entry) in saved.iter_mut().filter(|(k, _)| **k != id) {
                            let _ = other;
                            entry.2 = entry.2.iter().map(|t| if *t == old { new.clone() } else { t.clone() }).collect();
                            entry.2.sort();
                            entry.2.dedup();
                        }
                    }
                    saved.insert(id.clone(), (new, content, tags, fields));
                }
                Err(e) => assert!(e.contains("already exists") || e.contains("needs a title"), "step {step}: saving {id} failed: {e}"),
            }
        }

        // what is in the vault is what was saved (a link may have been rewritten by a rename, so those texts are not compared)
        let listed = list_notes_in(&conn).unwrap();
        for (id, (title, content, tags, fields)) in &saved {
            let got = load_note(&conn, id).unwrap().unwrap_or_else(|| panic!("step {step}: {id} is gone"));
            assert_eq!(&got.title, title, "step {step}: title of {id}");
            assert_eq!(&got.tags, tags, "step {step}: tags of {id}");
            if !has_links(content) {
                assert_eq!(&got.content, content, "step {step}: text of {id}");
            }
            let got_fields: Vec<(String, String)> = got.fields.iter().map(|f| (f.name.clone(), f.text.clone())).collect();
            if !fields.iter().any(|(_, t)| has_links(t)) {
                assert_eq!(got_fields, *fields, "step {step}: fields of {id}");
            }
            assert!(listed.iter().any(|r| &r.id == id), "step {step}: {id} is not listed");
        }
        let mut titles: Vec<&str> = listed.iter().map(|r| r.title.as_str()).filter(|t| !t.is_empty()).collect();
        titles.sort();
        let all = titles.len();
        titles.dedup();
        assert_eq!(titles.len(), all, "step {step}: two notes share a title");
        // an edge that names a note points at one that exists
        let dangling: i64 = conn
            .query_row("SELECT count(*) FROM note_edge WHERE dst_id IS NOT NULL AND dst_id NOT IN (SELECT id FROM notes)", [], |r| r.get(0))
            .unwrap();
        assert_eq!(dangling, 0, "step {step}: an edge points at a deleted note");
        let orphans: i64 = conn.query_row("SELECT count(*) FROM note_edge WHERE src_id NOT IN (SELECT id FROM notes)", [], |r| r.get(0)).unwrap();
        assert_eq!(orphans, 0, "step {step}: an edge comes from a deleted note");

        // every so often: write the vault to an encrypted file and read it back
        if step % 50 == 49 {
            let path = dir.join(format!("v{step}.vault.db"));
            crate::db::export_encrypted(&conn, &path, "pass phrase é").unwrap();
            let back = crate::db::open_vault(&path, "pass phrase é").unwrap();
            same(&snapshot(&conn), &snapshot(&back), &format!("step {step}, saved and reopened"));
            // and saving the same note again changes nothing
            for id in saved.keys() {
                let before = load_note(&back, id).unwrap().unwrap();
                let again = NoteIn {
                    id: id.clone(),
                    title: before.title.clone(),
                    content: before.content.clone(),
                    content_type: before.content_type.clone(),
                    tags: before.tags.clone(),
                    fields: before.fields.iter().map(|f| FieldIn { name: f.name.clone(), text: f.text.clone() }).collect(),
                };
                write_note_refreshing(&back, &again).unwrap();
                // another save is another revision, and nothing else
                let after = load_note(&back, id).unwrap().unwrap();
                let after = crate::note::NoteOut { revision: before.revision, ..after };
                assert_eq!(format!("{after:?}"), format!("{before:?}"), "step {step}: saving {id} twice");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_long_random_run_of_saves_and_deletes_is_kept_exactly_and_survives_a_trip_through_a_vault_file() {
    for seed in [0x9E37_79B9_7F4A_7C15, 42, 0xDEAD_BEEF_1234_5678, 7] {
        run(seed);
    }
}
