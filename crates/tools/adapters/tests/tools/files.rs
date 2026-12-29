//! As ferramentas em arquivos reais.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use jarvis_kernel::{Effect, ErrorCode};
use jarvis_tools_adapters::FileLimits;
use serde_json::json;

use crate::support::Project;

const SMALL: FileLimits = FileLimits {
    max_output_bytes: 40,
    max_file_bytes: 1_000,
    max_entries: 5,
};

#[test]
fn no_tool_leaves_the_project() {
    let project = Project::new("escape");
    project.link("../fora", "link");
    project.link("../fora/segredo", "arquivo");
    project.link("/etc", "absoluto");
    project.link("../fora/novo", "quebrado");
    project.link("nada", "solto");
    for path in [
        "../fora/segredo",
        "src/../../fora/segredo",
        "link/segredo",
        "arquivo",
        "absoluto/hostname",
        "/etc/hostname",
        "~/.bashrc",
    ] {
        for (tool, arguments) in [
            ("read_file", json!({"path": path})),
            ("list_files", json!({"path": path})),
            ("search_text", json!({"path": path, "text": "S"})),
            (
                "edit_file",
                json!({"path": path, "old": "SEGREDO", "new": "x"}),
            ),
        ] {
            let code = project.code(tool, &arguments);
            assert_eq!(code, ErrorCode::OutsideWorkspace, "{tool} {path}");
        }
    }
    for path in [
        "../fora/novo",
        "link/novo",
        "/tmp/novo",
        "~/novo",
        "a/../../novo",
    ] {
        let code = project.code("write_file", &json!({"path": path, "content": "x"}));
        assert_eq!(code, ErrorCode::OutsideWorkspace, "{path}");
    }
    for (path, code) in [
        ("quebrado", ErrorCode::InvalidArguments),
        ("quebrado/x", ErrorCode::OutsideWorkspace),
        ("solto/x", ErrorCode::NotFound),
        ("src/../novo", ErrorCode::OutsideWorkspace),
        ("src/lib.rs", ErrorCode::InvalidArguments),
    ] {
        let arguments = json!({"path": path, "content": "x"});
        assert_eq!(project.code("write_file", &arguments), code, "{path}");
    }
    // Tudo isto foi recusado antes mesmo de chegar à política.
    assert!(project.declared().is_empty());
    assert!(project.outside_is_intact());
}

#[test]
fn the_policy_sees_where_a_link_really_goes() {
    let project = Project::new("real_path");
    project.write(".git/config", "x");
    project.write("~a", "x");
    project.link(".git", "inocente");
    let read = |path: &str| {
        project.call("read_file", &json!({"path": path})).unwrap();
        project.declared()
    };
    assert_eq!(
        read("inocente/config"),
        [Effect::ReadPath(".git/config".to_owned())]
    );
    let absolute = project.root().join("src/lib.rs");
    assert_eq!(
        read(absolute.to_str().unwrap()),
        [Effect::ReadPath("src/lib.rs".to_owned())]
    );
    project.write("prod", "senha");
    project.link("prod", ".env");
    // Nem uma política que aceitasse isto abriria o arquivo.
    let env = project.code("read_file", &json!({"path": ".env"}));
    assert_eq!(env, ErrorCode::Unavailable);
    assert_eq!(project.declared(), [Effect::ReadPath(".env".to_owned())]);
    // Sem o `./`, a política leria isto como a pasta de outra pessoa.
    assert_eq!(read("./~a"), [Effect::ReadPath("./~a".to_owned())]);

    project.text(
        "write_file",
        &json!({"path": "inocente/hooks/x", "content": "x"}),
    );
    assert_eq!(
        project.declared(),
        [Effect::WritePath(".git/hooks/x".to_owned())]
    );
}

#[test]
fn a_link_swapped_after_the_authorization_is_noticed() {
    let mut project = Project::new("swap");
    project.write(".env", "senha");
    project.meanwhile = Some(|root| {
        let file = root.join("src/lib.rs");
        let _ = fs::remove_file(&file);
        let _ = std::os::unix::fs::symlink("../.env", &file);
    });
    let edit = json!({"path": "src/lib.rs", "old": "senha", "new": "x"});
    assert_eq!(project.code("edit_file", &edit), ErrorCode::Unavailable);
    assert_eq!(project.content(".env"), "senha");

    let mut project = Project::new("swap_new");
    project.write(".git/config", "x");
    project.meanwhile = Some(|root| {
        let _ = std::os::unix::fs::symlink(".git", root.join("novo"));
    });
    let create = json!({"path": "novo/x", "content": "x"});
    assert_eq!(project.code("write_file", &create), ErrorCode::Unavailable);
    assert!(!project.root().join(".git/x").exists());
}

#[test]
fn lists_what_matters() {
    let project = Project::new("list");
    project.write(".git/config", "x");
    project.write(".env", "x");
    project.write(".gitignore", "target/\n/raiz.log\n*.bak\n");
    project.write("target/x", "x");
    project.write("raiz.log", "x");
    project.write("src/raiz.log", "x");
    project.write("src/.gitignore", "*.tmp\n!fica.bak\n");
    project.write("src/a.tmp", "x");
    project.write("src/fica.bak", "x");
    project.write("src/some.bak", "x");
    project.write("zz/a.tmp", "x");
    project.link("src", "atalho");
    assert_eq!(
        project.text("list_files", &json!({"path": "."})),
        ".gitignore\natalho (link or special file)\nsrc/\nsrc/.gitignore\nsrc/fica.bak\n\
         src/lib.rs\nsrc/raiz.log\nzz/\nzz/a.tmp\n"
    );
    // As regras de cima continuam valendo quando se lista uma pasta de dentro.
    project.write("src/target/x", "x");
    project.write("src/b/c.tmp", "x");
    assert_eq!(
        project.text("list_files", &json!({"path": "src"})),
        "src/.gitignore\nsrc/b/\nsrc/fica.bak\nsrc/lib.rs\nsrc/raiz.log\n"
    );
    assert!(
        project
            .text("list_files", &json!({"path": "src/b"}))
            .contains("empty")
    );
}

#[test]
fn searches_literal_text_but_not_secrets() {
    let project = Project::new("search");
    project.write(".env", "soma(");
    project.write("bin", b"soma(\0");
    project.link(".env", "atalho");
    project.write("b.rs", format!("x\n  soma(1) {}\n", "é".repeat(300)));
    let found = project.text("search_text", &json!({"path": ".", "text": "soma("}));
    let lines: Vec<&str> = found.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("b.rs:2: soma(1) éé"));
    assert_eq!(lines[0].chars().count(), "b.rs:2: ".len() + 200);
    assert_eq!(lines[1], "src/lib.rs:1: fn soma() {");

    let one = project.text(
        "search_text",
        &json!({"path": "src/lib.rs", "text": "a - b"}),
    );
    assert_eq!(one, "src/lib.rs:2: a - b\n");
    let none = project.text("search_text", &json!({"path": ".", "text": "s.ma"}));
    assert_eq!(none, "no matches\n");
    project.write("crlf", "a\r\n\r\nb x x\r\nc\r\n");
    for (text, found) in [
        ("b x x\nc\n", "crlf:3: b x x\n"),
        ("x", "crlf:3: b x x\n"),
        ("c", "crlf:4: c\n"),
    ] {
        let arguments = json!({"path": "crlf", "text": text});
        assert_eq!(project.text("search_text", &arguments), found);
    }
    for text in ["", "\n"] {
        let code = project.code("search_text", &json!({"path": ".", "text": text}));
        assert_eq!(code, ErrorCode::InvalidArguments);
    }
}

#[test]
fn reads_in_parts() {
    let project = Project::with_limits("parts", SMALL);
    let numbers: String = (1..=20).map(|n| format!("linha {n}\n")).collect();
    project.write("n", numbers);
    let first = project.call("read_file", &json!({"path": "n"})).unwrap();
    assert!(first.truncated);
    assert_eq!(
        first.text,
        "linha 1\nlinha 2\nlinha 3\nlinha 4\nlinha 5\n[... 15 lines omitted; continue with start_line 6 ...]\n"
    );
    let last = json!({"path": "n", "start_line": 20});
    assert_eq!(project.text("read_file", &last), "linha 20\n");
    let two = project.text(
        "read_file",
        &json!({"path": "n", "start_line": 2, "max_lines": 1}),
    );
    assert_eq!(
        two,
        "linha 2\n[... 18 lines omitted; continue with start_line 3 ...]\n"
    );
    for start in [0, 21] {
        let code = project.code("read_file", &json!({"path": "n", "start_line": start}));
        assert_eq!(code, ErrorCode::InvalidArguments, "{start}");
    }

    project.write("misto", format!("a\n{}\nb\n", "x".repeat(50)));
    assert_eq!(
        project.text("read_file", &json!({"path": "misto"})),
        "a\n[... 2 lines omitted; continue with start_line 2 ...]\n"
    );
    project.write("longa", "é".repeat(300));
    let long = project
        .call("read_file", &json!({"path": "longa"}))
        .unwrap();
    assert!(long.truncated && long.text.contains("it has 600 bytes"));
    project.write("vazio", "");
    assert!(
        project
            .text("read_file", &json!({"path": "vazio"}))
            .contains("empty")
    );
}

#[test]
fn refuses_what_is_not_a_small_text_file() {
    let project = Project::with_limits("not_text", SMALL);
    project.write("grande", "a".repeat(1_001));
    project.write("nulo", b"a\0b");
    project.write("latin1", b"a\xe7b");
    for (path, code) in [
        ("grande", ErrorCode::TooLarge),
        ("nulo", ErrorCode::InvalidArguments),
        ("latin1", ErrorCode::InvalidArguments),
        ("src", ErrorCode::InvalidArguments),
        ("nada", ErrorCode::NotFound),
        ("nulo/x", ErrorCode::NotFound),
    ] {
        assert_eq!(
            project.code("read_file", &json!({"path": path})),
            code,
            "{path}"
        );
    }
    // Um soquete não é arquivo comum; abrir um pipe travaria do mesmo jeito.
    let _socket = std::os::unix::net::UnixListener::bind(project.root().join("s"));
    let code = project.code("read_file", &json!({"path": "s"}));
    assert_eq!(code, ErrorCode::InvalidArguments);
}

#[test]
fn long_walks_are_cut_and_can_be_cancelled() {
    let mut project = Project::with_limits("many", SMALL);
    for name in ["a", "b", "c", "d", "e", "f"] {
        project.write(name, "x");
    }
    for (tool, arguments) in [
        ("list_files", json!({"path": "."})),
        ("search_text", json!({"path": ".", "text": "y"})),
    ] {
        let output = project.call(tool, &arguments).unwrap();
        assert!(output.truncated && output.text.contains("too many files"));
    }
    project.cancelled = true;
    let code = project.code("list_files", &json!({"path": "."}));
    assert_eq!(code, ErrorCode::Unavailable);
}

#[test]
fn creates_only_new_files() {
    let project = Project::new("create");
    let create = |path: &str| project.call("write_file", &json!({"path": path, "content": "x\n"}));
    assert_eq!(
        create("a/b/c.rs").unwrap().text,
        "created a/b/c.rs with 1 lines\n"
    );
    assert_eq!(project.content("a/b/c.rs"), "x\n");
    for path in ["src/lib.rs", "src", "."] {
        assert_eq!(
            create(path).unwrap_err().0,
            ErrorCode::InvalidArguments,
            "{path}"
        );
    }
    assert!(project.content("src/lib.rs").contains("a - b"));
    assert!(create("src/lib.rs/x").is_err());
}

#[test]
fn replaces_only_a_file_it_has_seen_whole() {
    let project = Project::new("overwrite");
    let write = |path: &str, content: &str| {
        project.call("write_file", &json!({"path": path, "content": content}))
    };
    let read = |arguments: serde_json::Value| project.text("read_file", &arguments);
    let refused = |path: &str| {
        let (code, message) = write(path, "novo\n").unwrap_err();
        assert_eq!(code, ErrorCode::InvalidArguments);
        assert!(message.contains("already exists"), "{message}");
    };
    let file = project.root().join("src/lib.rs");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();

    refused("src/lib.rs");
    read(json!({"path": "src/lib.rs", "start_line": 2}));
    refused("src/lib.rs");
    read(json!({"path": "src/lib.rs"}));
    project.write("src/lib.rs", "outra pessoa mudou\n");
    refused("src/lib.rs");
    assert_eq!(project.content("src/lib.rs"), "outra pessoa mudou\n");

    read(json!({"path": "src/lib.rs"}));
    let text = write("src/lib.rs", "um\ndois\n").unwrap().text;
    assert_eq!(text, "replaced src/lib.rs: it had 1 lines, now it has 2\n");
    assert_eq!(project.content("src/lib.rs"), "um\ndois\n");
    let mode = fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o755);
    // Repetir igual não é progresso.
    assert!(write("src/lib.rs", "um\ndois\n").is_err());

    // O que ele mesmo escreveu ou editou, ele conhece.
    let edit = json!({"path": "src/lib.rs", "old": "dois", "new": "três"});
    project.text("edit_file", &edit);
    write("src/lib.rs", "quatro\n").unwrap();
    write("novo.txt", "a\n").unwrap();
    write("novo.txt", "b\n").unwrap();
    assert_eq!(project.content("novo.txt"), "b\n");

    // Editar um pedaço não mostra o resto.
    project.write("b.txt", "um\ndois\n");
    project.text(
        "edit_file",
        &json!({"path": "b.txt", "old": "um", "new": "1"}),
    );
    refused("b.txt");
}

#[test]
fn a_file_cut_by_the_limit_was_not_seen_whole() {
    let limits = FileLimits {
        max_output_bytes: 20,
        ..FileLimits::default()
    };
    let project = Project::with_limits("overwrite_cut", limits);
    project.write("longo.txt", "linha\n".repeat(10));
    project.text("read_file", &json!({"path": "longo.txt"}));
    let write = json!({"path": "longo.txt", "content": "x\n"});
    assert_eq!(
        project.code("write_file", &write),
        ErrorCode::InvalidArguments
    );
}

#[test]
fn replacing_keeps_the_protections_of_an_edit() {
    let project = Project::new("overwrite_guard");
    let read = |path: &str| project.text("read_file", &json!({"path": path}));
    let write = |path: &str, content: &str| {
        project.text("write_file", &json!({"path": path, "content": content}));
        project.declared()
    };
    let target = |path: &str| Effect::WritePath(path.to_owned());
    // Apagar um teste pede permissão, mesmo por um link de nome inocente.
    project.write("tests/a.rs", "assert_eq!(soma(), 5);\r\n");
    project.link("../tests/a.rs", "src/x.txt");
    read("src/x.txt");
    let kept = "assert_eq!(soma(), 5);\nnovo();\n";
    assert_eq!(write("src/x.txt", kept), [target("tests/a.rs")]);
    assert_eq!(project.content("tests/a.rs"), kept.replace('\n', "\r\n"));
    assert_eq!(
        write("src/x.txt", "nada\n"),
        [target("tests/a.rs"), Effect::ChangeTests]
    );

    read("src/lib.rs");
    write("src/lib.rs", "vazio\n");
    let history = project.history();
    let action = history.last_action(project.workspace()).unwrap().unwrap();
    history.undo(project.workspace(), action).unwrap();
    assert!(project.content("src/lib.rs").contains("a - b"));
}

#[test]
fn edits_keep_the_mode_and_the_previous_version() {
    let project = Project::new("edit");
    let file = project.root().join("src/lib.rs");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    let edit = json!({"path": "src/lib.rs", "old": "a - b", "new": "a + b"});
    assert_eq!(project.text("edit_file", &edit), "edited src/lib.rs\n");
    assert_eq!(project.content("src/lib.rs"), "fn soma() {\n    a + b\n}\n");
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o755
    );
    assert_eq!(fs::read_dir(project.root().join("src")).unwrap().count(), 1);

    let contents = project.snapshots().join("contents");
    let copies: Vec<_> = fs::read_dir(contents).unwrap().flatten().collect();
    assert_eq!(copies.len(), 1);
    let saved = fs::read_to_string(copies[0].path()).unwrap();
    assert_eq!(saved, "fn soma() {\n    a - b\n}\n");
    let mode = |path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(
        (mode(copies[0].path()), mode(project.snapshots())),
        (0o600, 0o700)
    );

    assert_eq!(project.code("edit_file", &edit), ErrorCode::NotFound);
}

#[test]
fn a_failed_edit_changes_nothing() {
    let edit = json!({"path": "src/lib.rs", "old": "a - b", "new": "a + b"});
    let set_mode = |path: std::path::PathBuf, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };

    let no_copy = Project::new("no_copy");
    fs::remove_dir(no_copy.snapshots()).unwrap();
    assert_eq!(no_copy.code("edit_file", &edit), ErrorCode::Unavailable);

    let no_space = Project::new("no_write");
    set_mode(no_space.root().join("src"), 0o555);
    assert_eq!(
        no_space.code("edit_file", &edit),
        ErrorCode::InvalidArguments
    );
    set_mode(no_space.root().join("src"), 0o755);

    let read_only = Project::new("read_only");
    set_mode(read_only.root().join("src/lib.rs"), 0o444);
    assert_eq!(
        read_only.code("edit_file", &edit),
        ErrorCode::InvalidArguments
    );

    let mut limits = SMALL;
    limits.max_file_bytes = 30;
    let too_large = Project::with_limits("too_large", limits);
    let grow = json!({"path": "src/lib.rs", "old": "a - b", "new": "a - b - c - d - e"});
    assert_eq!(too_large.code("edit_file", &grow), ErrorCode::TooLarge);

    for project in [no_copy, no_space, read_only, too_large] {
        assert_eq!(project.content("src/lib.rs"), "fn soma() {\n    a - b\n}\n");
        assert_eq!(fs::read_dir(project.root().join("src")).unwrap().count(), 1);
    }
}

#[test]
fn unknown_or_missing_arguments_are_refused() {
    let project = Project::new("arguments");
    for (tool, arguments) in [
        ("read_file", json!({})),
        ("read_file", json!({"path": "src/lib.rs", "risk": "R0"})),
        ("read_file", json!({"path": "src/lib.rs", "start_line": -1})),
        ("edit_file", json!({"path": "src/lib.rs", "old": "a"})),
        ("write_file", json!({"path": "x"})),
        ("list_files", json!({"path": 1})),
    ] {
        assert_eq!(project.code(tool, &arguments), ErrorCode::InvalidArguments);
    }
}

#[test]
fn a_new_module_comes_with_a_reminder_to_declare_it() {
    let project = Project::new("modules");
    project.write("src/a.rs", "mod dentro;\n");
    let created = |path: &str| {
        let text = project.text("write_file", &json!({"path": path, "content": "x\n"}));
        text.lines().nth(1).map(str::to_owned)
    };
    let note = |parent: &str, module: &str| {
        Some(format!(
            "note: this file is not compiled until {parent} has: mod {module}; \
             and what other files use from it must be pub"
        ))
    };
    assert_eq!(created("src/primo.rs"), note("src/lib.rs", "primo"));
    assert_eq!(created("src/b/mod.rs"), note("src/lib.rs", "b"));
    assert_eq!(created("src/a/fora.rs"), note("src/a.rs", "fora"));
    for silent in [
        "src/a/dentro.rs",
        "src/main.rs",
        "src/bin/x.rs",
        "tests/x.rs",
        "src/x.txt",
        "x.rs",
    ] {
        assert_eq!(created(silent), None, "{silent}");
    }
}

#[test]
fn the_overview_hides_secrets_and_ignored_files() {
    let project = Project::new("overview");
    project.write(".env", "SENHA=1");
    project.write(".gitignore", "gerado/\n");
    project.write("gerado/x.py", "");
    project.write("Cargo.toml", "");
    assert_eq!(
        project.overview(),
        "language: Rust; check it with: cargo test\nfiles:\n.gitignore\nCargo.toml\nsrc/lib.rs\n"
    );
}

#[test]
fn an_empty_file_can_be_filled_and_a_name_changed_everywhere() {
    let project = Project::new("edit_more");
    project.write("vazio.rs", "\n");
    let fill = json!({"path": "vazio.rs", "old": "", "new": "struct A;\nfn f(a: A) {}\n"});
    project.text("edit_file", &fill);
    let mut rename = json!({"path": "vazio.rs", "old": "A", "new": "B"});
    assert_eq!(
        project.code("edit_file", &rename),
        ErrorCode::MatchNotUnique
    );
    rename["all"] = json!(true);
    project.text("edit_file", &rename);
    assert_eq!(project.content("vazio.rs"), "struct B;\nfn f(a: B) {}\n");
    // Com conteúdo, `old` vazio não diz onde mudar.
    assert_eq!(
        project.code("edit_file", &fill),
        ErrorCode::InvalidArguments
    );
}

#[test]
fn an_edit_that_repeats_the_body_is_refused() {
    let project = Project::new("edit_braces");
    let before = project.content("src/lib.rs");
    let edit = json!({
        "path": "src/lib.rs", "old": "fn soma() {", "new": "fn soma() {\n    a + b\n}"
    });
    assert_eq!(
        project.code("edit_file", &edit),
        ErrorCode::InvalidArguments
    );
    assert_eq!(project.content("src/lib.rs"), before);
}

#[test]
fn changing_an_existing_test_is_declared() {
    let project = Project::new("edit_tests");
    let write = |path: &str| Effect::WritePath(path.to_owned());
    project.write("tests/a.rs", "assert_eq!(soma(), 5);\n");
    project.link("../tests/a.rs", "src/x.txt");
    // Um nome inocente não esconde o arquivo de verdade.
    let edit = |path: &str, old: &str, new: &str| {
        project.text("edit_file", &json!({"path": path, "old": old, "new": new}));
        project.declared()
    };
    let asked = [write("tests/a.rs"), Effect::ChangeTests];
    assert_eq!(edit("src/x.txt", "5", "6"), asked);
    assert_eq!(
        edit("tests/a.rs", "6);", "6);\nnovo();"),
        [write("tests/a.rs")]
    );
    assert_eq!(edit("src/lib.rs", "a - b", "a + b"), [write("src/lib.rs")]);

    project.text(
        "write_file",
        &json!({"path": "tests/b.rs", "content": "assert!(true);\n"}),
    );
    assert_eq!(edit("tests/b.rs", "true", "false"), [write("tests/b.rs")]);
}

#[test]
fn a_test_that_appears_during_the_question_is_not_changed() {
    let mut project = Project::new("edit_tests_race");
    project.write("src/a.rs", "fn a() -> u8 { 1 }\n");
    project.meanwhile = Some(|root| {
        std::fs::write(root.join("src/a.rs"), "#[cfg(test)]\nmod t { 1 }\n").unwrap();
    });
    let edit = json!({"path": "src/a.rs", "old": "1", "new": "2"});
    assert_eq!(project.code("edit_file", &edit), ErrorCode::Unavailable);
    assert!(project.content("src/a.rs").contains("{ 1 }"));
}

#[test]
fn a_line_break_inside_quotes_is_written_as_the_language_needs() {
    let project = Project::new("edit_breaks");
    for (path, expected) in [
        ("a.go", "f(\"oi\\n\")\n"),
        ("a.rs", "f(\"oi\n\")\n"),
        ("a.py", "f(\"oi\n\")\n"),
    ] {
        project.write(path, "f()\n");
        let edit = json!({"path": path, "old": "f()", "new": "f(\"oi\n\")"});
        project.text("edit_file", &edit);
        assert_eq!(project.content(path), expected, "{path}");
    }
}
