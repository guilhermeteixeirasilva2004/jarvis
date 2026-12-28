//! O caminho de uma ação, com política e ferramenta falsas que anotam a ordem.

#[cfg(test)]
mod support;

use std::time::Duration;

use jarvis_kernel::ErrorCode;
use jarvis_tools_core::{Decision, Flow};
use support::{World, code, output};

#[test]
fn an_allowed_action_is_authorized_then_run_then_recorded() {
    let world = World::new(Decision::Allow);
    let report = world.execute("read_file", r#"{"path":"a"}"#);
    assert_eq!(report.result, Ok(output()));
    assert_eq!(report.flow, Flow::Continue);
    assert_eq!(report.waited_for_user, Duration::from_secs(7));
    assert_eq!(
        world.log(),
        [
            r#"authorize [ReadPath("a")]"#,
            r#"run {"path":"a"} [ReadPath("a")]"#,
            "record true"
        ]
    );
}

#[test]
fn a_refused_action_never_runs() {
    for (decision, expected, flow) in [
        (
            Decision::DeniedByPolicy,
            ErrorCode::DeniedByPolicy,
            Flow::Continue,
        ),
        (
            Decision::DeniedByUser,
            ErrorCode::DeniedByUser,
            Flow::Continue,
        ),
        (Decision::Stop, ErrorCode::DeniedByUser, Flow::StoppedByUser),
        (Decision::Unavailable, ErrorCode::Unavailable, Flow::Halt),
    ] {
        let world = World::new(decision);
        let report = world.execute("read_file", r#"{"path":"a"}"#);
        assert_eq!((code(&report), report.flow), (expected, flow));
        assert_eq!(world.log().len(), 1, "{decision:?}");
    }
}

#[test]
fn a_failed_action_is_recorded_as_failed() {
    let mut world = World::new(Decision::Allow);
    world.tool_fails = true;
    let report = world.execute("read_file", r#"{"path":"a"}"#);
    assert_eq!(
        (code(&report), report.flow),
        (ErrorCode::NotFound, Flow::Continue)
    );
    assert_eq!(world.log().last().unwrap(), "record false");
}

#[test]
fn a_result_that_cannot_be_recorded_halts() {
    let mut world = World::new(Decision::Allow);
    world.audit_fails = true;
    let report = world.execute("read_file", r#"{"path":"a"}"#);
    assert_eq!(report.flow, Flow::Halt);
}

#[test]
fn unknown_tools_and_bad_arguments_stop_before_the_policy() {
    let world = World::new(Decision::Allow);
    let unknown = world.execute("outra", "{}");
    assert_eq!(code(&unknown), ErrorCode::UnknownTool);
    let invalid = world.execute("read_file", "{}");
    assert_eq!(code(&invalid), ErrorCode::InvalidArguments);
    assert!(world.log().is_empty());
}

#[test]
fn refusing_a_test_change_says_what_to_do_instead() {
    let world = World::new(Decision::DeniedByUser);
    let report = world.execute("read_file", "tests");
    assert_eq!(code(&report), ErrorCode::DeniedByUser);
    let message = report.result.unwrap_err().error.message;
    assert!(message.contains("fix it there"), "{message}");
    assert_eq!(report.waited_for_user, Duration::from_secs(7));
    let stopped = World::new(Decision::Stop).execute("read_file", "tests");
    assert_eq!(stopped.flow, Flow::StoppedByUser);
}
