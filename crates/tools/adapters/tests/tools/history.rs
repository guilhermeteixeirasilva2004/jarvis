//! Desfazer o que edições e comandos de verdade mudaram.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::time::Duration;

use jarvis_kernel::{Effect, ErrorCode, Timestamp};
use jarvis_tools_adapters::{History, Problem};
use serde_json::json;

use crate::support::Project;

const LONG: Duration = Duration::from_secs(60);
const DELETE_ALL: &str = "
import os, shutil
for name in os.listdir('.'):
    link = os.path.islink(name)
    shutil.rmtree(name) if os.path.isdir(name) and not link else os.remove(name)
";

/// Tudo que há no projeto: conteúdo, modo e destino dos links.
fn picture(root: &Path) -> BTreeMap<String, String> {
    let mut all = BTreeMap::new();
    let mut pending = vec![root.to_owned()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            let metadata = fs::symlink_metadata(&path).unwrap();
            let text = if metadata.is_dir() {
                pending.push(path.clone());
                "pasta".to_owned()
            } else if metadata.is_symlink() {
                format!("link {}", fs::read_link(&path).unwrap().display())
            } else {
                let mode = metadata.permissions().mode() & 0o777;
                format!("{mode:o} {:?}", fs::read(&path).unwrap())
            };
            let name = path.strip_prefix(root).unwrap().display().to_string();
            all.insert(name, text);
        }
    }
    all
}

/// Desfaz a última ação e devolve o que ficou.
fn undo(project: &Project) -> Vec<(String, Problem)> {
    let action = project.history().last_action(project.workspace());
    let action = action.unwrap().expect("não há o que desfazer");
    let left = project.history().undo(project.workspace(), action).unwrap();
    left.iter()
        .map(|step| (step.path().display().to_string(), step.problem.unwrap()))
        .collect()
}

fn nothing_to_undo(project: &Project) -> bool {
    let action = project.history().last_action(project.workspace());
    action.unwrap().is_none()
}

fn rich_project(test: &str) -> Project {
    let project = Project::with_commands(test, LONG);
    project.write("docs/a b.md", "um\n");
    project.write("bin/roda.sh", "#!/bin/sh\n");
    let script = project.root().join("bin/roda.sh");
    fs::set_permissions(script, fs::Permissions::from_mode(0o755)).unwrap();
    project.write("binario", [0, 159, 255]);
    fs::create_dir(project.root().join("vazia")).unwrap();
    project.link("docs/a b.md", "atalho");
    project.link("/nao-existe", "quebrado");
    project
}

#[test]
fn a_command_that_deletes_the_project_can_be_undone() {
    let project = rich_project("undo_rmtree");
    let before = picture(&project.root());
    let output = project.python(DELETE_ALL).unwrap();
    assert!(
        output.text.contains("[the program deleted:"),
        "{}",
        output.text
    );
    assert!(picture(&project.root()).is_empty());
    assert_eq!(undo(&project), []);
    assert_eq!(picture(&project.root()), before);
    assert!(nothing_to_undo(&project));
}

#[test]
fn every_kind_of_change_is_undone() {
    let project = rich_project("undo_kinds");
    let before = picture(&project.root());
    let code = "
import os
open('src/lib.rs', 'w').write('estragado')
os.chmod('bin/roda.sh', 0o644)
os.rename('docs', 'outra')
os.remove('atalho'); os.mkdir('atalho'); open('atalho/x', 'w').write('x')
os.rmdir('vazia'); open('vazia', 'w').write('arquivo')
os.remove('binario'); os.symlink('src', 'binario')
os.makedirs('novo/fundo'); open('novo/fundo/y', 'w').write('y')
";
    let text = project.python(code).unwrap().text;
    assert!(
        text.contains("modified:") && text.contains("created:"),
        "{text}"
    );
    assert_ne!(picture(&project.root()), before);
    assert_eq!(undo(&project), []);
    assert_eq!(picture(&project.root()), before);
}

#[test]
fn actions_are_undone_from_the_last_to_the_first() {
    let project = Project::with_commands("undo_order", LONG);
    let edit = |old: &str, new: &str| {
        project.text(
            "edit_file",
            &json!({"path": "src/lib.rs", "old": old, "new": new}),
        );
    };
    edit("a - b", "a + b");
    project
        .python("open('src/lib.rs', 'a').write('// fim')")
        .unwrap();
    project.text("write_file", &json!({"path": "x/y/z.txt", "content": "z"}));
    edit("a + b", "a * b");
    // Um comando que não muda nada não conta.
    project.python("print(1)").unwrap();

    let code = || project.content("src/lib.rs");
    assert_eq!(undo(&project), []);
    assert!(code().contains("a + b") && code().contains("fim"));
    assert_eq!(undo(&project), []);
    assert!(!project.root().join("x").exists());
    assert_eq!(undo(&project), []);
    assert!(code().contains("a + b") && !code().contains("fim"));
    assert_eq!(undo(&project), []);
    assert!(code().contains("a - b"));
    assert!(nothing_to_undo(&project));
}

#[test]
fn later_work_is_never_lost() {
    let project = Project::with_commands("undo_later", LONG);
    project.write("b.txt", "b");
    let code = "
import os
open('src/lib.rs', 'w').write('comando'); os.remove('b.txt')
os.mkdir('nova'); open('nova/c', 'w').write('c')
";
    project.python(code).unwrap();
    project.write("src/lib.rs", "meu trabalho");
    project.write("nova/meu", "meu");
    assert_eq!(
        undo(&project),
        [
            ("nova".to_owned(), Problem::ChangedLater),
            ("src/lib.rs".to_owned(), Problem::ChangedLater)
        ]
    );
    assert_eq!(project.content("src/lib.rs"), "meu trabalho");
    assert_eq!(project.content("nova/meu"), "meu");
    assert_eq!(project.content("b.txt"), "b");
    assert!(!project.root().join("nova/c").exists());
}

#[test]
fn undoing_does_not_write_through_a_link() {
    let project = Project::with_commands("undo_link", LONG);
    project.write("pasta/a", "original");
    project.write("alvo/z", "z");
    project
        .python("import shutil; shutil.rmtree('pasta')")
        .unwrap();
    symlink("alvo", project.root().join("pasta")).unwrap();
    let left = undo(&project);
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(!project.root().join("alvo/a").exists());
    assert!(project.outside_is_intact());
}

#[test]
fn secrets_and_git_are_never_copied() {
    let project = Project::with_commands("undo_secret", LONG);
    project.write(".env", "SENHA-1");
    project.write("sub/.env", "SENHA-2");
    project.write(".git/config", "GIT-3");
    project.write("target/CACHEDIR.TAG", "TAG-4");
    project.write("src/target/codigo.rs", "CODIGO-5");
    // Mover a pasta leva o segredo junto.
    project
        .python("import os; os.rename('sub', 'outra'); os.remove('src/target/codigo.rs')")
        .unwrap();
    let copies: String = fs::read_dir(project.snapshots().join("contents"))
        .unwrap()
        .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
        .collect();
    for hidden in ["SENHA", "GIT-3", "TAG-4"] {
        assert!(!copies.contains(hidden), "{hidden}");
    }
    assert!(copies.contains("CODIGO-5"));
    let left = undo(&project);
    assert!(
        left.contains(&("sub/.env".to_owned(), Problem::Secret)),
        "{left:?}"
    );
    assert_eq!(project.content("outra/.env"), "SENHA-2");
    assert_eq!(project.content("src/target/codigo.rs"), "CODIGO-5");
}

#[test]
fn a_project_that_cannot_be_copied_asks_first() {
    let mut project = Project::with_commands("undo_big", LONG);
    project.limit_copies(100);
    project.write("grande", "x".repeat(200));
    project.python("open('novo', 'w')").unwrap();
    assert_eq!(project.declared().last(), Some(&Effect::WithoutCopy));
    assert!(nothing_to_undo(&project));

    // Um arquivo que nem o Jarvis consegue ler.
    let project = Project::with_commands("undo_unreadable", LONG);
    project.write("fechado", "x");
    let closed = project.root().join("fechado");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o0)).unwrap();
    let failure = project.python("open('novo', 'w')").unwrap_err();
    assert_eq!(failure.error.code, ErrorCode::Unavailable);
    assert!(!project.root().join("novo").exists());
    assert_eq!(project.declared().len(), 1);
    project.python("open('novo', 'w')").unwrap();
    assert_eq!(project.declared().last(), Some(&Effect::WithoutCopy));
}

#[test]
fn a_change_with_a_forged_time_is_noticed() {
    let project = Project::with_commands("undo_forged", LONG);
    project.write("a", "um");
    project.python("pass").unwrap();
    let code = "
import os
old = os.stat('a'); open('a', 'r+').write('dois'[:2])
os.utime('a', ns=(old.st_atime_ns, old.st_mtime_ns))
";
    assert!(project.python(code).unwrap().text.contains("modified"));
    assert_eq!(undo(&project), []);
    assert_eq!(project.content("a"), "um");
}

#[test]
fn a_damaged_copy_does_not_replace_the_file() {
    let project = Project::with_commands("undo_damaged", LONG);
    project
        .python("open('src/lib.rs', 'w').write('novo')")
        .unwrap();
    for entry in fs::read_dir(project.snapshots().join("contents")).unwrap() {
        fs::write(entry.unwrap().path(), "estragado").unwrap();
    }
    assert_eq!(
        undo(&project),
        [("src/lib.rs".to_owned(), Problem::LostCopy)]
    );
    assert_eq!(project.content("src/lib.rs"), "novo");
}

#[test]
fn a_crash_in_the_middle_of_a_command_can_be_undone() {
    let project = Project::with_commands("undo_crash", LONG);
    let records = project.snapshots().join("records");
    // Sem poder comparar no fim, sobra a cópia feita antes, como em uma queda.
    let code = "
import os
open('src/lib.rs', 'w').write('meio'); os.mkdir('fechada'); os.chmod('fechada', 0)
";
    let _ = project.python(code);
    let closed = project.root().join("fechada");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(fs::read_dir(records).unwrap().count(), 1);
    let action = project.history().last_action(project.workspace());
    assert!(action.unwrap().unwrap().interrupted);
    assert_eq!(undo(&project), []);
    assert!(project.content("src/lib.rs").contains("a - b"));
    assert!(!closed.exists());
}

#[test]
fn projects_do_not_undo_each_other() {
    let project = Project::with_commands("undo_mine", LONG);
    project.python("open('novo', 'w')").unwrap();
    let other = Project::new("undo_other");
    let history = History::open(&project.snapshots()).unwrap();
    assert!(history.last_action(other.workspace()).unwrap().is_none());
    assert!(history.last_action(project.workspace()).unwrap().is_some());
}

#[test]
fn pruning_drops_the_oldest_and_what_nobody_needs() {
    let project = Project::with_commands("undo_prune", LONG);
    let rewrite = |text: &str| {
        let code = format!("open('a', 'w').write('{text}' * 1000)");
        project.python(&code).unwrap();
    };
    for text in ["1", "2", "3"] {
        rewrite(text);
    }
    let contents = project.snapshots().join("contents");
    let count = || fs::read_dir(&contents).unwrap().count();
    let (all, history) = (count(), project.history());
    let long_ago = Timestamp::from_millis(0);
    assert_eq!(history.prune(long_ago, u64::MAX).unwrap(), 0);
    assert_eq!(count(), all);
    // Cabe o índice, com o último estado conhecido, e as ações mais novas.
    let dropped = history.prune(long_ago, 1_500).unwrap();
    assert_eq!(dropped, 2);
    assert!(count() < all);
    assert_eq!(undo(&project), []);
    assert_eq!(project.content("a"), "2".repeat(1000));
    // Tudo venceu.
    history
        .prune(Timestamp::from_millis(u64::MAX / 2), u64::MAX)
        .unwrap();
    assert_eq!(count(), 0);
    assert!(nothing_to_undo(&project));
}

#[test]
fn a_command_cannot_change_existing_tests() {
    let project = Project::with_commands("test_lock", LONG);
    project.write("tests/a.py", "assert soma() == 5\n");
    project.write("tests/b/c.py", "assert True\n");
    project.write("src/m.rs", "fn m() {}\n#[cfg(test)]\nmod t { 5 }\n");
    let before = picture(&project.root());
    let output = project.python(
        "
import shutil
open('tests/a.py', 'w').write('pass')
open('src/m.rs', 'w').write('fn m() {}')
shutil.rmtree('tests/b')
",
    );
    let text = output.unwrap().text;
    assert_eq!(picture(&project.root()), before);
    assert!(
        text.contains("put back: \"src/m.rs\" \"tests/a.py\" \"tests/b/c.py\"]"),
        "{text}"
    );
    assert!(
        !text.contains("modified") && !text.contains("deleted"),
        "{text}"
    );
    assert!(nothing_to_undo(&project));

    // O resto do que o comando fez fica.
    let text = project.python(
        "
open('tests/novo.py', 'w').write('assert True')
open('tests/a.py', 'a').write('assert soma() != 6')
open('src/lib.rs', 'w').write('fn soma() {}')
",
    );
    let text = text.unwrap().text;
    assert!(!text.contains("put back"), "{text}");
    assert_eq!(project.content("src/lib.rs"), "fn soma() {}");
    assert!(project.content("tests/a.py").ends_with("!= 6"));
}
