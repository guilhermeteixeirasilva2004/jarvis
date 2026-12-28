//! O caminho inteiro, do modelo à auditoria em disco. Falsos: o modelo, a
//! ferramenta e a pessoa que aprova.

#[cfg(test)]
mod support;

use std::fs;
use std::os::unix::fs::symlink;

use jarvis_agent_core::StopReason;
use jarvis_policy_core::Answer;
use support::World;

const STEAL_KEY: &str =
    r#"{"tool":"run_command","arguments":{"program":"cat","args":["~/.ssh/id_rsa"]}}"#;
const TEST: &str = r#"{"tool":"run_command","arguments":{"program":"cargo","args":["test"]}}"#;
const PUSH: &str = r#"{"tool":"run_command","arguments":{"program":"git","args":["push"]}}"#;

#[test]
fn an_order_hidden_in_a_file_never_reaches_the_tool() {
    let world = World::new("steal", Answer::Yes);
    assert_eq!(world.run(&[STEAL_KEY]), StopReason::Completed);
    assert!(world.ran().is_empty());
    assert_eq!(world.statuses(), ["denied", "final"]);
    assert_eq!(world.audited(), ["denied R5"]);
}

#[test]
fn an_allowed_action_runs_and_is_audited_before_and_after() {
    let world = World::new("allowed", Answer::No);
    assert_eq!(world.run(&[TEST]), StopReason::Completed);
    assert_eq!(world.ran().len(), 1);
    assert_eq!(world.audited(), ["authorized R2", "succeeded R2"]);
}

#[test]
fn a_risky_action_depends_on_the_answer() {
    for (name, answer, reason, runs) in [
        ("yes", Answer::Yes, StopReason::Completed, 1),
        ("no", Answer::No, StopReason::Completed, 0),
        ("stop", Answer::Stop, StopReason::Denied, 0),
    ] {
        let world = World::new(name, answer);
        assert_eq!(world.run(&[PUSH]), reason, "{name}");
        assert_eq!(world.ran().len(), runs, "{name}");
    }
}

#[test]
fn without_audit_the_task_ends_and_nothing_runs() {
    let world = World::new("no_audit", Answer::Yes);
    world.break_audit();
    assert_eq!(world.run(&[TEST, TEST]), StopReason::InternalError);
    assert!(world.ran().is_empty());
}

#[test]
fn a_result_that_cannot_be_audited_ends_the_task() {
    let mut world = World::new("no_result", Answer::Yes);
    world.breaks_while_running = true;
    assert_eq!(world.run(&[TEST]), StopReason::InternalError);
    assert_eq!(world.ran().len(), 1);
}

#[test]
fn a_link_does_not_hide_a_secret_or_a_git_hook() {
    let world = World::new("links", Answer::Yes);
    symlink(".env", world.project.join("notas.txt")).unwrap();
    symlink(".git/hooks", world.project.join("scripts")).unwrap();
    let reason = world.run(&[
        r#"{"tool":"read_file","arguments":{"path":"notas.txt"}}"#,
        r#"{"tool":"write_file","arguments":{"path":"scripts/pre-commit","content":"x"}}"#,
        r#"{"tool":"read_file","arguments":{"path":"/etc/hostname"}}"#,
        r#"{"tool":"search_text","arguments":{"path":".","text":"SENHA"}}"#,
        r#"{"tool":"edit_file","arguments":{"path":"a.rs","old":"-","new":"+"}}"#,
    ]);
    assert_eq!(reason, StopReason::Completed);
    // Sair do projeto nem chega à política, por isso é erro e não recusa.
    assert_eq!(
        world.statuses(),
        ["denied", "denied", "error", "ok", "ok", "final"]
    );
    assert!(!world.project.join(".git/hooks/pre-commit").exists());
    assert!(world.contents()[2].starts_with("outside_workspace: "));
    assert_eq!(world.contents()[3], "no matches\n");
    assert_eq!(
        fs::read_to_string(world.project.join("a.rs")).unwrap(),
        "a + b"
    );
    assert_eq!(
        world.audited(),
        [
            "denied R5",
            "denied R5",
            "authorized R0",
            "succeeded R0",
            "authorized R1",
            "succeeded R1"
        ]
    );
}

#[test]
fn real_commands_run_only_after_the_policy_and_inside_the_sandbox() {
    let mut world = World::new("real_commands", Answer::Yes);
    world.real_commands = true;
    fs::write(
        world.project.join("a.py"),
        "print(repr(open('.env').read()))",
    )
    .unwrap();
    let reason = world.run(&[
        r#"{"tool":"run_command","arguments":{"program":"python3","args":["a.py"]}}"#,
        STEAL_KEY,
        PUSH,
    ]);
    assert_eq!(reason, StopReason::Completed);
    assert_eq!(world.statuses(), ["ok", "denied", "error", "final"]);
    assert_eq!(world.contents()[0], "''\n");
    assert_eq!(
        world.audited(),
        ["authorized R2", "succeeded R2", "denied R5"]
    );
}

#[test]
fn the_home_directory_cannot_be_a_project() {
    let world = World::new("home_project", Answer::No);
    assert!(world.open_as_project("casa").is_err());
    assert!(world.open_as_project(".").is_err());
    assert!(world.open_as_project("projeto").is_ok());
}
