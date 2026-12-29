//! Contrato de `MemoryStore` em um banco de verdade.

#[cfg(test)]
mod support;

use nexus_memory_core::{MemoryStore, NoteText};
use support::Database;

#[test]
fn a_note_survives_reopening_and_is_not_repeated() {
    let database = Database::new("reopen");
    let id = database.save("usa a porta 4317", Some("/a"));
    assert_eq!(database.save("usa a porta 4317", Some("/a")), id);
    assert_ne!(database.save("usa a porta 4317", None), id);
    let notes = database.store().list().unwrap();
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[1].text, "usa a porta 4317");
    assert_eq!(notes[1].project.as_deref(), Some("/a"));
    assert_eq!(notes[1].source, "agent");
    assert_eq!(notes[1].created_at, "2026-12-28T00:00:00.000Z");
}

#[test]
fn each_project_sees_its_notes_and_the_global_ones() {
    let database = Database::new("projects");
    database.save("porta do a", Some("/a"));
    database.save("porta do b", Some("/b"));
    database.save("porta de todos", None);
    let store = database.store();
    for found in [
        store.search("porta", "/a", 5).unwrap(),
        store.recent("/a", 5).unwrap(),
    ] {
        let mut texts: Vec<_> = found.into_iter().map(|note| note.text).collect();
        texts.sort();
        assert_eq!(texts, ["porta de todos", "porta do a"]);
    }
    assert_eq!(store.recent("/a", 1).unwrap()[0].text, "porta de todos");
    assert_eq!(store.search("porta", "/a", 1).unwrap().len(), 1);
    let about_user = store.about_user(5).unwrap();
    assert_eq!(about_user.len(), 1);
    assert_eq!(about_user[0].text, "porta de todos");
    assert!(store.about_user(0).unwrap().is_empty());
}

#[test]
fn the_search_ignores_accents_plurals_and_query_syntax() {
    let database = Database::new("search");
    database.save("os testes de função ficam em tests/", Some("/a"));
    let found = |text: &str| database.store().search(text, "/a", 5).unwrap().len();
    for hit in [
        "FUNCAO",
        "roda o teste",
        "função\" OR x",
        "a NEAR( teste",
        "-teste",
    ] {
        assert_eq!(found(hit), 1, "{hit}");
    }
    for miss in ["banana", "", "de em", "\"*(", "body:nada"] {
        assert_eq!(found(miss), 0, "{miss}");
    }
}

#[test]
fn the_best_match_comes_first() {
    let database = Database::new("rank");
    database.save("o servidor de testes usa a porta 4317", Some("/a"));
    database.save("o projeto usa SQLite", Some("/a"));
    let found = database
        .store()
        .search("qual porta o servidor usa", "/a", 5)
        .unwrap();
    assert!(found[0].text.contains("4317"));
}

#[test]
fn correcting_and_deleting_also_change_the_search() {
    let database = Database::new("change");
    let id = database.save("usa banana", Some("/a"));
    let store = database.store();
    assert!(
        store
            .correct(id, &NoteText::parse("usa abacate").unwrap())
            .unwrap()
    );
    assert!(store.search("banana", "/a", 5).unwrap().is_empty());
    let found = store.search("abacate", "/a", 5).unwrap();
    assert_eq!((found[0].id, found[0].source.as_str()), (id, "user"));

    assert!(store.delete(id).unwrap());
    assert!(!store.delete(id).unwrap());
    assert!(!store.correct(id, &NoteText::parse("x").unwrap()).unwrap());
    assert!(store.list().unwrap().is_empty());
    drop(store);
    assert!(
        !database.has_bytes("abacate"),
        "o texto apagado ficou no arquivo"
    );
    // O número de uma nota apagada nunca volta para outra.
    assert!(database.save("outra", Some("/a")) > id);
}

#[test]
fn a_failure_is_an_error() {
    let database = Database::new("failure");
    let store = database.store();
    database.sql("DROP TABLE memory_notes");
    assert!(store.search("porta", "/a", 5).is_err());
    assert!(store.recent("/a", 5).is_err());
}
