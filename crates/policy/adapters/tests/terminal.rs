//! Pergunta no terminal, com teclado e tela falsos.

#[cfg(test)]
mod support {
    pub mod terminal;
}

use std::time::Duration;

use nexus_policy_core::Answer;
use support::terminal::{TIMEOUT, Terminal};

#[test]
fn clear_answers_are_understood() {
    for (typed, answer) in [
        ("s", Answer::Yes),
        (" SIM ", Answer::Yes),
        ("n", Answer::No),
        ("Não", Answer::No),
        ("p", Answer::Stop),
        ("parar", Answer::Stop),
    ] {
        assert_eq!(Terminal::typing(&[typed]).ask("{}"), answer, "{typed}");
    }
}

#[test]
fn anything_else_asks_again() {
    let terminal = Terminal::typing(&["", "y", "simm", "n"]);
    assert_eq!(terminal.ask("{}"), Answer::No);
    assert_eq!(terminal.shown().matches("[s] sim").count(), 4);
}

#[test]
fn what_was_typed_before_the_question_does_not_count() {
    let terminal = Terminal::typing(&["n"]);
    terminal.type_now("s");
    assert_eq!(terminal.ask("{}"), Answer::No);
}

#[test]
fn silence_cancellation_and_no_terminal_mean_no() {
    let mut silent = Terminal::typing(&[]);
    silent.pause = TIMEOUT;
    assert_eq!(silent.ask("{}"), Answer::No);
    assert!(silent.shown().contains("Sem resposta"));

    // Mesmo um sim que chega depois do prazo.
    let mut late = Terminal::typing(&["s"]);
    late.pause = TIMEOUT + Duration::from_secs(1);
    assert_eq!(late.ask("{}"), Answer::No);

    let mut cancelled = Terminal::typing(&["s"]);
    cancelled.cancelled = true;
    assert_eq!(cancelled.ask("{}"), Answer::No);

    let mut closed = Terminal::typing(&[]);
    closed.disconnect();
    assert_eq!(closed.ask("{}"), Answer::No);
}

#[test]
fn a_question_that_cannot_be_shown_is_a_no() {
    let mut terminal = Terminal::typing(&["s"]);
    terminal.broken_screen = true;
    assert_eq!(terminal.ask("{}"), Answer::No);
}

#[test]
fn the_question_shows_the_real_action_without_hostile_characters() {
    let terminal = Terminal::typing(&["n"]);
    terminal.ask("{\"path\":\"/tmp/x\u{1b}[2J\u{202e}\"}");
    let shown = terminal.shown();
    for expected in [
        "R3",
        "ferramenta: read_file",
        "ação: ler /tmp/x",
        "arquivo: src/a.rs (+2 -1)",
        r#"argumentos: {"path":"/tmp/x\u{1b}[2J\u{202e}"}"#,
        "não há o que desfazer",
    ] {
        assert!(shown.contains(expected), "{expected}: {shown}");
    }
    assert!(!shown.contains(['\u{1b}', '\u{202e}']));
}
