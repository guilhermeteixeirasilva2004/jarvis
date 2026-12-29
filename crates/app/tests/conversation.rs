//! Sessões e notas pelo caminho inteiro, com bancos de verdade. Falsos: o
//! modelo e a pessoa que aprova.

#[cfg(test)]
mod support {
    pub mod talk;
}

use nexus_agent_core::StopReason;
use nexus_policy_core::Answer;
use support::talk::World;

const REMEMBER: &str =
    r#"{"tool":"remember","arguments":{"text":"o servidor de testes usa a porta 4317"}}"#;

#[test]
fn a_saved_note_reappears_in_the_next_session() {
    let world = World::new("next_session", Answer::Yes);
    world.talk(1, "a", |talk| {
        assert_eq!(
            talk.ask("lembra da porta", &[REMEMBER]),
            StopReason::Completed
        );
    });
    let asked = world.asked();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].ends_with("\"o servidor de testes usa a porta 4317\""));

    world.talk(2, "a", |talk| {
        talk.ask("qual é a porta do servidor?", &[]);
        let expected = "<data source=\"memory\">\n- o servidor de testes usa a porta 4317\n</data>";
        assert!(talk.seen().contains(expected));
        // Outra sessão: a nota volta, a conversa não.
        assert!(!talk.seen().contains("lembra da porta"));
    });
    world.talk(3, "b", |talk| {
        talk.ask("qual é a porta do servidor?", &[]);
        assert!(!talk.seen().contains("4317"), "nota de outro projeto");
    });
}

#[test]
fn a_note_about_the_user_is_known_in_every_project() {
    let note = r#"{"tool":"remember","arguments":{"about":"user","text":"o nome é Ana"}}"#;
    let world = World::new("about_user", Answer::Yes);
    world.talk(1, "a", |talk| {
        talk.ask("lembra do meu nome", &[note]);
    });
    assert!(world.asked()[0].contains("TODOS os projetos"));
    world.talk(2, "b", |talk| {
        talk.ask("crie uma página", &[]);
        assert!(
            talk.seen()
                .contains("<data source=\"memory\">\n- o nome é Ana\n</data>")
        );
    });
}

#[test]
fn a_note_is_saved_only_with_a_yes() {
    let secret = r#"{"tool":"remember","arguments":{"text":"a senha do banco é abc"}}"#;
    for (name, answer, action, questions, reason) in [
        ("no", Answer::No, REMEMBER, 1, StopReason::Completed),
        ("stop", Answer::Stop, REMEMBER, 1, StopReason::Denied),
        ("secret", Answer::Yes, secret, 0, StopReason::Completed),
    ] {
        let world = World::new(name, answer);
        world.talk(1, "a", |talk| {
            assert_eq!(talk.ask("lembra", &[action]), reason, "{name}")
        });
        assert_eq!(world.asked().len(), questions, "{name}");
        assert_eq!(world.count("memory_notes"), 0, "{name}");
    }
}

#[test]
fn requests_in_the_same_session_share_the_conversation() {
    let world = World::new("same_session", Answer::No);
    world.talk(1, "a", |talk| {
        talk.ask("primeiro pedido", &[]);
        talk.ask("segundo pedido", &[]);
        assert!(talk.seen().contains("primeiro pedido") && talk.seen().contains("fim"));
    });
    assert_eq!(world.count("agent_tasks"), 2);
}

#[test]
fn an_action_is_on_disk_before_anyone_can_approve_it() {
    let world = World::new("before", Answer::Yes);
    world.talk(1, "a", |talk| {
        talk.ask("lembra", &[REMEMBER]);
    });
    assert_eq!(world.status_when_asked(), ["unknown"]);
    assert_eq!(
        world.text("SELECT group_concat(status) FROM agent_steps"),
        "ok,final"
    );
}

#[test]
fn a_full_disk_ends_the_task_before_the_action() {
    let world = World::new("full", Answer::Yes);
    world.talk(1, "a", |talk| {
        world.sql(
            "CREATE TRIGGER cheio BEFORE INSERT ON agent_steps
             BEGIN SELECT RAISE(ABORT, 'disco cheio'); END;",
        );
        assert_eq!(talk.ask("lembra", &[REMEMBER]), StopReason::InternalError);
    });
    assert!(world.asked().is_empty());
    assert_eq!(world.count("memory_notes"), 0);
}

#[test]
fn without_notes_the_request_still_runs() {
    let world = World::new("no_notes", Answer::No);
    world.talk(1, "a", |talk| {
        world.sql("DROP TABLE memory_notes");
        assert_eq!(talk.ask("oi", &[]), StopReason::Completed);
    });
}

#[test]
fn typed_requests_are_answered_until_the_user_leaves() {
    let world = World::new("typed", Answer::No);
    world.talk(1, "a", |talk| {
        // Linhas coladas juntas são um pedido só.
        let screen = talk.type_lines(&["olha este erro:", "linha 2"]);
        assert!(screen.contains("nexus> fim"));
        assert!(talk.seen().ends_with("olha este erro:\nlinha 2"));
        for nothing in ["sair", "  ", " sair "] {
            assert!(!talk.type_lines(&[nothing]).contains("nexus>"));
        }
        let huge = "x".repeat(200_000);
        assert!(talk.type_lines(&[&huge]).contains("grande demais"));
    });
    assert_eq!(world.count("agent_tasks"), 1);
}

#[test]
fn ctrl_c_cancels_the_task_and_a_second_one_leaves() {
    let world = World::new("ctrl_c", Answer::Yes);
    let results = "SELECT group_concat(stop_reason) FROM agent_tasks";
    world.talk(1, "a", |talk| {
        // O que já estava digitado não vira um pedido depois do cancelamento.
        let screen = talk.type_and_press(&["um"], &[1]);
        assert_eq!(screen.matches("[parou: cancelado por você]").count(), 1);
        assert_eq!(screen.matches("você> ").count(), 1 + 1, "{screen}");
    });
    assert_eq!(world.text(results), "cancelled");
    world.talk(2, "a", |talk| {
        let screen = talk.type_and_press(&["três"], &[2]);
        assert!(screen.contains("cancelado por você"));
        assert_eq!(screen.matches("você> ").count(), 1, "{screen}");
    });
    assert_eq!(world.text(results), "cancelled,cancelled");
    world.talk(3, "a", |talk| {
        talk.type_lines(&["quatro"]);
        assert!(talk.press_leaves(), "a tarefa já tinha acabado");
    });
}

#[test]
fn a_similar_task_is_remembered_in_another_conversation_of_the_project() {
    let world = World::new("past_tasks", Answer::Yes);
    world.talk(1, "a", |talk| {
        talk.ask("guarda a porta do servidor", &[REMEMBER]);
        // Na própria conversa ela já aparece inteira.
        talk.ask("muda a porta do servidor", &[]);
        assert!(!talk.seen().contains("past_tasks"));
    });
    world.sql("UPDATE agent_tasks SET helped = 0; DELETE FROM memory_notes;");
    world.talk(2, "a", |talk| {
        talk.ask("troca a porta do servidor", &[]);
        let seen = talk.seen();
        assert!(
            seen.contains("<data source=\"past_tasks\">\n- request: guarda a porta do servidor")
        );
        assert!(seen.contains("the user said it DID NOT HELP"));
        talk.ask("escreve um poema", &[]);
        assert!(!talk.seen().contains("past_tasks"), "outro assunto");
    });
    world.talk(3, "b", |talk| {
        talk.ask("troca a porta do servidor", &[]);
        assert!(
            !talk.seen().contains("past_tasks"),
            "tarefa de outro projeto"
        );
    });
    // Um segredo na resposta deixa a tarefa toda de fora.
    world.sql("UPDATE agent_steps SET content = 'a senha é batata' WHERE status = 'final'");
    world.talk(4, "a", |talk| {
        talk.ask("troca a porta do servidor", &[]);
        assert!(!talk.seen().contains("past_tasks"), "segredo");
    });
}

#[test]
fn past_tasks_give_way_to_a_request_that_barely_fits() {
    let world = World::new("past_tasks_large", Answer::Yes);
    world.talk(1, "a", |talk| {
        talk.ask("guarda a porta do servidor", &[REMEMBER]);
    });
    world.sql("DELETE FROM memory_notes");
    let long = |spaces: usize| format!("porta do servidor{}", " ".repeat(spaces));
    // O maior pedido que cabe em um projeto sem lembranças.
    let mut largest = 0;
    world.talk(2, "b", |talk| {
        let mut refused = 200_000;
        while refused - largest > 1 {
            let middle = usize::midpoint(largest, refused);
            if talk.try_ask(&long(middle)).is_some() {
                largest = middle;
            } else {
                refused = middle;
            }
        }
    });
    world.talk(3, "a", |talk| {
        assert_eq!(talk.try_ask(&long(0)), Some(StopReason::Completed));
        assert!(talk.seen().contains("past_tasks"));
        assert_eq!(talk.try_ask(&long(largest)), Some(StopReason::Completed));
        assert!(!talk.seen().contains("past_tasks"));
    });
}
