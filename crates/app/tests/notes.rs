//! `jarvisd notas`, com o binário de verdade.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use support::World;

#[cfg(test)]
mod support {
    use super::*;

    pub struct World {
        home: PathBuf,
        pub project: PathBuf,
    }

    impl World {
        pub fn new(test: &str) -> Self {
            let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("notes_cli_{test}"));
            let _ = fs::remove_dir_all(&home);
            let project = home.join("projeto");
            fs::create_dir_all(&project).unwrap();
            Self { home, project }
        }

        /// O que saiu, ou a mensagem de erro.
        pub fn notes_in(&self, directory: &Path, arguments: &[&str]) -> Result<String, String> {
            let output = Command::new(env!("CARGO_BIN_EXE_jarvisd"))
                .arg("notas")
                .args(arguments)
                .current_dir(directory)
                .env_clear()
                .env("HOME", &self.home)
                .output()
                .unwrap();
            if output.status.success() {
                Ok(String::from_utf8(output.stdout).unwrap())
            } else {
                Err(String::from_utf8(output.stderr).unwrap())
            }
        }

        pub fn notes(&self, arguments: &[&str]) -> Result<String, String> {
            self.notes_in(&self.project, arguments)
        }
    }
}

#[test]
fn notes_can_be_created_listed_corrected_and_deleted() {
    let world = World::new("all");
    assert_eq!(world.notes(&["listar"]).unwrap(), "nenhuma nota\n");
    let project = world.project.canonicalize().unwrap();
    let created = world.notes(&["criar", "usa", "a porta 4317"]).unwrap();
    assert_eq!(
        created,
        format!("nota 1 guardada ({})\n", project.display())
    );
    world
        .notes(&["criar", "--global", "responda curto"])
        .unwrap();
    let list = world.notes(&["listar"]).unwrap();
    assert!(list.contains("usa a porta 4317") && list.contains("você"));
    assert!(list.contains("todos os projetos\n    responda curto"));

    world.notes(&["corrigir", "1", "usa a porta 9"]).unwrap();
    world.notes(&["apagar", "2"]).unwrap();
    let list = world.notes(&["listar"]).unwrap();
    assert!(list.contains("porta 9") && !list.contains("4317") && !list.contains("curto"));
}

#[test]
fn mistakes_change_nothing() {
    let world = World::new("mistakes");
    for (arguments, message) in [
        (&["criar", "a senha é abc"][..], "segredo nunca vira nota"),
        (&["criar"], "uso:"),
        (&["criar", "--globl", "x"], "uso:"),
        (&["criar", ""], "vazia"),
        (&["apagar", "x"], "uso:"),
        (&["apagar", "7"], "não existe nota 7"),
        (&["corrigir", "7", "x"], "não existe nota 7"),
        (&["corrigir", "7"], "uso:"),
        (&[], "uso:"),
    ] {
        let error = world.notes(arguments).unwrap_err();
        assert!(error.contains(message), "{arguments:?}: {error}");
    }
    let home = world.project.parent().unwrap();
    let error = world.notes_in(home, &["criar", "x"]).unwrap_err();
    assert!(error.contains("--global"));
    assert_eq!(world.notes(&["listar"]).unwrap(), "nenhuma nota\n");
}
