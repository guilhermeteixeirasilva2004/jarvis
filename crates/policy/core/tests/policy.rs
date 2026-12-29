//! Da ação ao veredito, com aprovação e auditoria falsas.

#[cfg(test)]
mod support;

use std::time::Duration;

use jarvis_kernel::Effect;
use jarvis_policy_core::{Answer, Undo, Verdict};
use support::{World, run};

fn read(path: &str) -> Effect {
    Effect::ReadPath(path.to_owned())
}

#[test]
fn low_risk_runs_without_asking() {
    let world = World::new(Answer::No);
    for effect in [
        read("a"),
        Effect::WritePath("a".to_owned()),
        run("cargo", &["test"]),
    ] {
        assert_eq!(world.authorize(effect), Verdict::Allowed);
    }
    assert_eq!(world.asked(), 0);
    assert_eq!(world.events()[0], "authorized R0 policy");
}

#[test]
fn medium_risk_follows_the_answer() {
    for (answer, verdict, event) in [
        (Answer::Yes, Verdict::Allowed, "authorized R3 user"),
        (Answer::No, Verdict::DeniedByUser, "denied R3 user"),
        (Answer::Stop, Verdict::Stopped, "denied R3 user"),
    ] {
        let world = World::new(answer);
        assert_eq!(world.authorize(read("/tmp/x")), verdict);
        assert_eq!((world.asked(), world.events()), (1, vec![event.to_owned()]));
    }
}

#[test]
fn every_risky_action_asks_again() {
    let world = World::new(Answer::Yes);
    for _ in 0..3 {
        world.authorize(run("git", &["push"]));
    }
    assert_eq!(world.asked(), 3);
}

#[test]
fn the_question_says_what_is_touched_and_how_to_undo() {
    let world = World::new(Answer::No);
    world.authorize(read("../x"));
    world.authorize(Effect::WritePath("/tmp/y".to_owned()));
    world.authorize(run("git", &["push"]));
    world.authorize(Effect::SaveNote("n".to_owned()));
    assert_eq!(
        world.questions(),
        [
            ("ler /home/u/x".to_owned(), Undo::NotNeeded),
            ("escrever em /tmp/y".to_owned(), Undo::Impossible),
            ("executar git \"push\"".to_owned(), Undo::RestoreFiles),
            (
                "guardar para as próximas conversas deste projeto: \"n\"".to_owned(),
                Undo::DeleteNote
            )
        ]
    );
}

#[test]
fn forbidden_is_denied_without_even_asking() {
    let world = World::new(Answer::Yes);
    for effect in [
        read("~/.ssh/id_rsa"),
        run("cat", &["a"]),
        run("sudo", &["ls"]),
    ] {
        assert_eq!(world.authorize(effect), Verdict::DeniedByPolicy);
    }
    assert_eq!(world.asked(), 0);
    assert_eq!(world.events(), vec!["denied R5 policy"; 3]);
}

#[test]
fn time_waiting_for_the_user_is_reported() {
    let world = World::new(Answer::Yes);
    assert_eq!(world.wait_for(read("/tmp/x")), Duration::from_secs(9));
    assert_eq!(world.wait_for(read("a")), Duration::ZERO);
}

#[test]
fn without_audit_nothing_runs_ever_again() {
    let mut world = World::new(Answer::Yes);
    world.audit_fails = true;
    assert_eq!(world.authorize(read("a")), Verdict::Unavailable);
    // Mesmo que a gravação volte, só uma nova partida libera.
    let mut world = World::new(Answer::Yes);
    world.fails_only_at = Some(1);
    let verdicts = world.authorize_twice(read("a"));
    assert_eq!(verdicts, [Verdict::Unavailable, Verdict::Unavailable]);
}

#[test]
fn a_denial_that_cannot_be_recorded_is_still_a_denial() {
    let mut world = World::new(Answer::Yes);
    world.audit_fails = true;
    assert_eq!(
        world.authorize(read("~/.ssh/id_rsa")),
        Verdict::DeniedByPolicy
    );
}
