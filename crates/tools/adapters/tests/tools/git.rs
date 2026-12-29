//! O git de verdade, em repositórios de mentira. Vários deles tentam fazer o
//! Nexus executar um programa, gravar um segredo ou mexer na `main`.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use nexus_kernel::{Effect, ErrorCode};
use serde_json::json;

use crate::support::Project;

fn on_branch(test: &str) -> Project {
    let project = Project::with_git(test);
    project.by_hand(&["switch", "--quiet", "-c", "feat/x"]);
    project
}

fn commit(project: &Project, paths: &[&str]) -> Result<String, (ErrorCode, String)> {
    let arguments = json!({"message": "feat: muda", "paths": paths});
    project
        .call("git_commit", &arguments)
        .map(|output| output.text)
}

fn commits(project: &Project) -> String {
    project.by_hand(&["rev-list", "--count", "HEAD"])
}

/// Um programa que deixa uma marca se alguém o executar.
fn trap(project: &Project, path: &str) -> String {
    project.write(
        path,
        "#!/bin/sh\ntouch \"$(dirname \"$0\")/EXECUTOU\"\ncat\n",
    );
    let full = project.root().join(path);
    fs::set_permissions(&full, fs::Permissions::from_mode(0o755)).unwrap();
    full.to_str().unwrap().to_owned()
}

#[test]
fn a_commit_has_only_what_was_asked_and_shown() {
    let project = on_branch("git_commit");
    project.write("src/lib.rs", "fn soma() {\n    a + b\n}\n");
    project.write("novo.txt", "um\n");
    project.write("outro.txt", "fica\n");
    project.write("separado.txt", "do usuário\n");
    project.by_hand(&["add", "separado.txt"]);

    let text = commit(&project, &["./src/", "novo.txt"]).unwrap();
    assert!(text.contains("on branch feat/x, 2 files"), "{text}");
    let changed = ["show", "--name-only", "--format=%an <%ae>|%cn|%s", "HEAD"];
    assert_eq!(
        project.by_hand(&changed),
        "Ana <ana@teste>|Ana|feat: muda\n\nnovo.txt\nsrc/lib.rs"
    );
    let status = project.by_hand(&["status", "--porcelain"]);
    assert_eq!(status, "A  separado.txt\n?? outro.txt");
    assert_eq!(project.by_hand(&["rev-list", "--count", "main"]), "1");

    let [Effect::GitCommit(plan)] = &project.declared()[..] else {
        panic!("wrong effects");
    };
    assert_eq!((plan.files[1].added, plan.files[1].removed), (1, 1));
    assert!(plan.files[1].diff.contains("-    a - b\n+    a + b\n"));
    assert_eq!(plan.author, "Ana <ana@teste>");
}

#[test]
fn deleted_and_oddly_named_files_are_only_names() {
    let project = on_branch("git_names");
    fs::remove_file(project.root().join("src/lib.rs")).unwrap();
    let names = [
        "-x",
        "--all",
        ":(glob)*",
        "com espaço",
        "a\"b",
        "ação\n1",
        "~casa",
    ];
    for name in names {
        project.write(name, "x\n");
    }
    project.write("fica", "x\n");
    let mut asked = names.to_vec();
    asked.retain(|name| !name.starts_with('~'));
    asked.push("./~casa");
    asked.push("src");
    commit(&project, &asked).unwrap();
    let saved = project.by_hand(&["ls-tree", "-r", "-z", "--name-only", "HEAD"]);
    let mut saved: Vec<&str> = saved.split_terminator('\0').collect();
    saved.sort_unstable();
    let mut expected = names.to_vec();
    expected.sort_unstable();
    assert_eq!(saved, expected);
}

#[test]
fn the_main_branch_is_never_touched() {
    let project = Project::with_git("git_main");
    project.write("a", "x");
    let (code, message) = commit(&project, &["."]).unwrap_err();
    assert_eq!(code, ErrorCode::InvalidArguments);
    assert!(message.contains("git_branch"), "{message}");

    // Aqui o principal se chama `producao`.
    project.by_hand(&["switch", "--quiet", "-c", "producao"]);
    let head = "refs/remotes/origin/HEAD";
    project.by_hand(&["symbolic-ref", head, "refs/remotes/origin/producao"]);
    assert!(commit(&project, &["."]).is_err());

    project.by_hand(&["switch", "--quiet", "--detach"]);
    assert!(commit(&project, &["."]).is_err());
    assert_eq!(commits(&project), "1");
}

#[test]
fn a_branch_is_created_and_keeps_the_changes() {
    let project = Project::with_git("git_branch");
    project.write("src/lib.rs", "mudou\n");
    let branch = |name: &str| project.call("git_branch", &json!({ "name": name }));
    for bad in [
        "main", "master", "", "-x", "--orphan", "a b", "a..b", "x.lock", "ação", "HEAD", "@",
    ] {
        assert!(branch(bad).is_err(), "{bad}");
    }
    branch("feat/y").unwrap();
    assert_eq!(project.by_hand(&["branch", "--show-current"]), "feat/y");
    assert_eq!(project.content("src/lib.rs"), "mudou\n");
    let expected = Effect::GitBranch {
        name: "feat/y".to_owned(),
        from: "main".to_owned(),
    };
    assert_eq!(project.declared(), [expected]);
    assert!(branch("feat/y").is_err());
    commit(&project, &["."]).unwrap();
}

#[test]
fn a_project_without_git_starts_one_and_commits_on_the_empty_main() {
    let project = Project::with_git("alone_git_init");
    fs::remove_dir_all(project.root().join(".git")).unwrap();
    assert_eq!(project.git_tools(), ["git_init"]);
    let by_command = json!({"program": "git", "args": ["init"]});
    let (_, message) = project.call("run_command", &by_command).unwrap_err();
    assert!(message.contains("git_init"), "{message}");

    project.text("git_init", &json!({}));
    assert_eq!(project.declared(), [Effect::GitInit]);
    assert!(project.offers_git());
    assert!(!project.root().join(".git/hooks").exists());
    assert!(project.call("git_init", &json!({})).is_err());
    let (_, message) = commit(&project, &["."]).unwrap_err();
    assert!(message.contains("user.email"), "{message}");

    project.by_hand(&["config", "user.name", "Ana"]);
    project.by_hand(&["config", "user.email", "ana@teste"]);
    commit(&project, &["."]).unwrap();
    assert_eq!(
        project.by_hand(&["log", "--format=%s %D"]),
        "feat: muda HEAD -> main"
    );
    // Só o primeiro.
    project.write("a", "x");
    assert!(commit(&project, &["."]).is_err());
    let (_, message) = project.call("run_command", &by_command).unwrap_err();
    assert!(message.contains("git_commit"), "{message}");
    fs::remove_dir_all(project.home().parent().unwrap()).unwrap();
}

#[test]
fn a_project_inside_another_repository_does_not_start_one() {
    let project = Project::with_git("alone_git_inside");
    fs::remove_dir_all(project.root().join(".git")).unwrap();
    fs::create_dir(project.home().parent().unwrap().join(".git")).unwrap();
    assert!(project.git_tools().is_empty());
    assert!(project.call("git_init", &json!({})).is_err());
    assert!(!project.root().join(".git").exists());
    fs::remove_dir_all(project.home().parent().unwrap()).unwrap();
}

#[test]
fn hooks_and_programs_of_the_repository_never_run() {
    let project = on_branch("git_hooks");
    let hooks = [
        "pre-commit",
        "commit-msg",
        "post-commit",
        "post-checkout",
        "reference-transaction",
        "post-index-change",
    ];
    for hook in hooks {
        trap(&project, &format!(".git/hooks/{hook}"));
        trap(&project, &format!("ganchos/{hook}"));
    }
    let ganchos = project.root().join("ganchos");
    let ganchos = ganchos.to_str().unwrap();
    let monitor = trap(&project, "monitor/x");
    for (key, value) in [
        ("core.hooksPath", ganchos),
        ("core.fsmonitor", &monitor),
        ("commit.gpgSign", "true"),
        ("gpg.program", &monitor),
        ("diff.external", &monitor),
        ("core.pager", &monitor),
        ("core.editor", &monitor),
    ] {
        project.by_hand(&["config", key, value]);
    }
    project.write("a", "x");
    let config = project.content(".git/config");
    commit(&project, &["a"]).unwrap();
    project.text("git_branch", &json!({"name": "feat/w"}));
    for place in [".git/hooks", "ganchos", "monitor"] {
        assert!(
            !project.root().join(place).join("EXECUTOU").exists(),
            "{place}"
        );
    }
    assert_eq!(project.content(".git/config"), config);
}

#[test]
fn a_repository_with_filters_is_left_to_the_user() {
    let project = on_branch("git_filters");
    project.write("a", "x");
    // Como o Git LFS, com o programa só na configuração do usuário.
    project.write(".gitattributes", "a filter=lfs\n");
    assert_eq!(
        commit(&project, &["a"]).unwrap_err().0,
        ErrorCode::DeniedByPolicy
    );
    fs::remove_file(project.root().join(".gitattributes")).unwrap();

    let program = trap(&project, "filtro/x");
    // Vem de um arquivo do projeto, que o modelo poderia escrever.
    project.write("extra", format!("[filter \"f\"]\n\tclean = {program}\n"));
    project.by_hand(&["config", "include.path", "../extra"]);
    assert_eq!(
        commit(&project, &["a"]).unwrap_err().0,
        ErrorCode::DeniedByPolicy
    );
    assert!(!project.root().join("filtro/EXECUTOU").exists());
    assert_eq!(commits(&project), "1");
}

#[test]
fn secrets_stay_out_and_whole() {
    let project = on_branch("git_secrets");
    // Um segredo que já estava no git não pode virar um arquivo vazio.
    project.write("app/.env", "SENHA=1");
    project.by_hand(&["add", "."]);
    project.by_hand(&["commit", "--quiet", "-m", "descuido"]);
    project.write("app/.env", "SENHA=2");
    // O nome do destino é comum, mas ele também é escondido do sandbox.
    project.write("config/dev.txt", "SENHA=3");
    project.link("config/dev.txt", ".env");
    project.write("bom", "x");

    let text = commit(&project, &["."]).unwrap();
    assert!(text.contains("1 files") && text.contains("3 files that look like secrets"));
    assert_eq!(project.by_hand(&["show", "HEAD:app/.env"]), "SENHA=1");
    assert_eq!(project.content("app/.env"), "SENHA=2");
    let tree = project.by_hand(&["ls-tree", "-r", "--name-only", "HEAD"]);
    assert_eq!(tree, "app/.env\nbom\nsrc/lib.rs");
    let [Effect::GitCommit(plan)] = &project.declared()[..] else {
        panic!("wrong effects");
    };
    assert_eq!(plan.left_out, [".env", "app/.env", "config/dev.txt"]);

    let (code, _) = commit(&project, &["app/.env"]).unwrap_err();
    assert_eq!(code, ErrorCode::DeniedByPolicy);
    project.write("codigo.rs", "let k = \"CHAVE-SECRETA\";\n");
    let (code, message) = commit(&project, &["."]).unwrap_err();
    assert_eq!(code, ErrorCode::DeniedByPolicy);
    assert!(message.contains("codigo.rs") && !message.contains("CHAVE-SECRETA"));
}

#[test]
fn a_change_during_the_question_stops_the_commit() {
    let mut project = on_branch("git_race");
    project.write("a", "mostrado\n");
    project.meanwhile = Some(|root| fs::write(root.join("a"), "trocado\n").unwrap());
    let (code, message) = commit(&project, &["a"]).unwrap_err();
    assert_eq!(code, ErrorCode::Unavailable);
    assert!(message.contains("changed while"), "{message}");
    assert_eq!(commits(&project), "1");
    assert_eq!(project.by_hand(&["status", "--porcelain"]), "?? a");

    project.meanwhile = Some(|root| {
        fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    });
    assert!(commit(&project, &["a"]).is_err());
    assert_eq!(project.by_hand(&["rev-list", "--count", "main"]), "1");
}

#[test]
fn strange_repositories_are_refused() {
    let project = on_branch("git_strange");
    project.write("a", "x");
    project.write(".git/MERGE_HEAD", "x");
    let (_, message) = commit(&project, &["a"]).unwrap_err();
    assert!(message.contains("not finished"), "{message}");
    fs::remove_file(project.root().join(".git/MERGE_HEAD")).unwrap();

    for nothing in ["src", "nao-existe", "../fora"] {
        assert!(commit(&project, &[nothing]).is_err(), "{nothing}");
    }
    assert!(commit(&project, &[]).is_err());

    // Um `.git` que leva a outro lugar.
    let git = project.root().join(".git");
    fs::rename(&git, project.home().join("git")).unwrap();
    project.link("../casa/git", ".git");
    assert!(!project.offers_git());
    assert!(commit(&project, &["a"]).is_err());
}

#[test]
fn the_author_comes_from_the_project_or_from_the_user() {
    let project = on_branch("git_author");
    project.by_hand(&["config", "--unset", "user.email"]);
    project.write("a", "x");
    let (_, message) = commit(&project, &["a"]).unwrap_err();
    assert!(message.contains("user.email"), "{message}");

    let user = "[user]\n\tname = Outra\n\temail = casa@teste\n[github]\n\ttoken = abc\n";
    fs::write(project.home().join(".gitconfig"), user).unwrap();
    commit(&project, &["a"]).unwrap();
    let author = project.by_hand(&["log", "-1", "--format=%an <%ae>"]);
    assert_eq!(author, "Ana <casa@teste>");
}
