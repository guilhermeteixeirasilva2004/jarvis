//! O caminho inteiro, do modelo à auditoria em disco. Falsos: o modelo, a
//! ferramenta e a pessoa que aprova.

#[cfg(test)]
mod support;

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
