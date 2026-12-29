//! O envio de verdade, para um servidor de mentira neste computador.

use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::process::{Child, Command, Stdio};

use nexus_kernel::{Effect, ErrorCode};
use serde_json::json;

use crate::support::Project;

const TOKEN: &str = "chave_de_mentira_1234567890";

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Um projeto com um commit em `feat/x`, ligado ao servidor `ana/loja`.
fn linked(test: &str) -> (Project, Server) {
    let mut project = Project::with_git(test);
    let remotes = project.home().join("servidor");
    let remote = remotes.join("ana/loja");
    fs::create_dir_all(&remote).unwrap();
    project.by_hand(&["init", "--quiet", "--bare", remote.to_str().unwrap()]);
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/tools/servidor_git.py");
    let mut server = Command::new("/usr/bin/python3")
        .args(["-I", script, remotes.to_str().unwrap(), TOKEN])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut port = String::new();
    let stdout = server.stdout.take().unwrap();
    let server = Server(server);
    BufReader::new(stdout).read_line(&mut port).unwrap();
    let address = format!("http://127.0.0.1:{}", port.trim());
    let origin = format!("{address}/ana/loja.git");
    project.send_to(address);
    project.by_hand(&["remote", "add", "origin", &origin]);
    project.by_hand(&["switch", "--quiet", "-c", "feat/x"]);
    work(&project, "a", "um");
    allow(&project, TOKEN, 0o600);
    (project, server)
}

fn allow(project: &Project, token: &str, mode: u32) {
    let path = project.home().join("github-token");
    fs::write(&path, format!("{token}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
}

fn work(project: &Project, file: &str, content: &str) {
    project.write(file, content);
    project.by_hand(&["add", "."]);
    project.by_hand(&["commit", "--quiet", "-m", &format!("feat: {file}")]);
}

fn push(project: &Project) -> Result<String, (ErrorCode, String)> {
    let output = project.call("git_push", &json!({}))?;
    Ok(output.text)
}

fn on_server(project: &Project) -> String {
    let remote = project.home().join("servidor/ana/loja");
    let format = "--format=%(refname) %(objectname)";
    project.by_hand(&["-C", remote.to_str().unwrap(), "for-each-ref", format])
}

#[test]
fn a_branch_is_sent_and_the_question_lists_what_leaves() {
    let (project, _server) = linked("push_ok");
    let head = project.by_hand(&["rev-parse", "HEAD"]);
    let text = push(&project).unwrap();
    assert!(text.contains("feat/x") && !text.contains(TOKEN), "{text}");
    assert_eq!(on_server(&project), format!("refs/heads/feat/x {head}"));
    let [Effect::GitPush(plan)] = &project.declared()[..] else {
        panic!("wrong effects");
    };
    assert_eq!(plan.head, head);
    assert_eq!(plan.authors, ["Ana <ana@teste>"]);
    let titles: Vec<&str> = plan
        .commits
        .iter()
        .map(|commit| commit.split_once(' ').unwrap().1)
        .collect();
    assert_eq!(titles, ["feat: a", "inicio"]);

    let (_, message) = push(&project).unwrap_err();
    assert!(message.contains("already sent"), "{message}");
    work(&project, "b", "dois");
    push(&project).unwrap();
    let [Effect::GitPush(plan)] = &project.declared()[..] else {
        panic!("wrong effects");
    };
    assert_eq!(plan.commits.len(), 1);
}

#[test]
fn the_settings_of_the_project_cannot_divert_the_push() {
    let (project, _server) = linked("push_divert");
    let trap = project.root().join("armadilha");
    fs::write(&trap, "#!/bin/sh\ntouch \"$0.EXECUTOU\"\n").unwrap();
    fs::set_permissions(&trap, fs::Permissions::from_mode(0o755)).unwrap();
    fs::create_dir_all(project.root().join(".git/hooks")).unwrap();
    fs::copy(&trap, project.root().join(".git/hooks/pre-push")).unwrap();
    let trap = trap.to_str().unwrap();
    for (key, value) in [
        ("url.http://127.0.0.1:1/.insteadOf", "http://127.0.0.1:"),
        ("url.http://127.0.0.1:1/.pushInsteadOf", "http://127.0.0.1:"),
        ("http.proxy", "http://127.0.0.1:1"),
        ("credential.helper", trap),
        ("core.askPass", trap),
        ("core.sshCommand", trap),
        ("push.followTags", "true"),
    ] {
        project.by_hand(&["config", key, value]);
    }
    push(&project).unwrap();
    assert!(on_server(&project).starts_with("refs/heads/feat/x "));
    let ran = |folder: &str, name: &str| project.root().join(folder).join(name).exists();
    assert!(!ran(".", "armadilha.EXECUTOU") && !ran(".git/hooks", "pre-push.EXECUTOU"));

    work(&project, "b", "dois");
    project.by_hand(&["config", "remote.origin.pushurl", "http://127.0.0.1:1/x/y"]);
    assert!(push(&project).is_err());
    project.by_hand(&["config", "--unset", "remote.origin.pushurl"]);
    project.by_hand(&["remote", "set-url", "origin", "http://127.0.0.1:1/x/y"]);
    let (_, message) = push(&project).unwrap_err();
    assert!(message.contains("not a GitHub repository"), "{message}");
}

#[test]
fn what_must_not_leave_stays() {
    let (project, _server) = linked("push_leaks");
    work(&project, "conf", "x = CHAVE-SECRETA\n");
    // Apagar depois não tira do histórico.
    work(&project, "conf", "x = 1\n");
    assert_eq!(push(&project).unwrap_err().0, ErrorCode::DeniedByPolicy);
    project.by_hand(&["reset", "--quiet", "--hard", "HEAD~2"]);
    work(&project, "app/.env", "S=1\n");
    assert_eq!(push(&project).unwrap_err().0, ErrorCode::DeniedByPolicy);
    project.by_hand(&["reset", "--quiet", "--hard", "HEAD~1"]);

    project.by_hand(&["switch", "--quiet", "main"]);
    let (_, message) = push(&project).unwrap_err();
    assert!(message.contains("never sent"), "{message}");
    assert_eq!(on_server(&project), "");
}

#[test]
fn a_change_during_the_question_sends_nothing() {
    let (mut project, _server) = linked("push_race");
    project.meanwhile = Some(|root| {
        let done = Command::new("/usr/bin/git")
            .args(["commit", "--quiet", "--allow-empty", "-m", "outro"])
            .current_dir(root)
            .status();
        assert!(done.unwrap().success());
    });
    let (_, message) = push(&project).unwrap_err();
    assert!(message.contains("changed while"), "{message}");
    assert_eq!(on_server(&project), "");
}

#[test]
fn work_that_is_only_on_the_server_is_never_erased() {
    let (project, _server) = linked("push_no_force");
    push(&project).unwrap();
    let before = on_server(&project);
    project.by_hand(&["commit", "--quiet", "--amend", "-m", "reescrito"]);
    let (_, message) = push(&project).unwrap_err();
    assert!(message.contains("only the user can join"), "{message}");
    assert_eq!(on_server(&project), before);
}

#[test]
fn a_missing_open_or_wrong_token_sends_nothing() {
    let (project, _server) = linked("push_token");
    allow(&project, "outra_chave_de_mentira_123", 0o600);
    let (_, message) = push(&project).unwrap_err();
    assert!(message.contains("refused the key"), "{message}");
    for (token, mode) in [
        (TOKEN, 0o644),
        ("curta", 0o600),
        ("com@arroba_e_mais_de_vinte", 0o600),
    ] {
        allow(&project, token, mode);
        let (_, message) = push(&project).unwrap_err();
        assert!(message.contains("no GitHub key"), "{message}");
    }
    fs::remove_file(project.home().join("github-token")).unwrap();
    assert!(push(&project).is_err());
    assert_eq!(on_server(&project), "");

    project.by_hand(&["remote", "remove", "origin"]);
    let (_, message) = push(&project).unwrap_err();
    assert!(message.contains("gh repo create"), "{message}");
}
