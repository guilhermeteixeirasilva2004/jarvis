//! Sessões em um banco de verdade.

#[cfg(test)]
mod support {
    pub mod database;
}

use nexus_agent_core::{
    Episode, PastTask, ProposedAction, SessionStore, StepStatus, StopReason, ToolStatus,
};
use nexus_kernel::Timestamp;
use support::database::{Database, action, step, task};

const START: Timestamp = Timestamp::from_millis(1_798_416_000_000);

fn past(request: &str, answer: Option<&str>) -> PastTask {
    PastTask {
        request: request.to_owned(),
        actions: vec![],
        answer: answer.map(str::to_owned),
    }
}

#[test]
fn a_finished_conversation_is_loaded_in_order() {
    let database = Database::new("conversation");
    let store = database.store();
    for (id, request, reason) in [
        (1, "primeiro", StopReason::Completed),
        (2, "segundo", StopReason::StepLimit),
        (3, "terceiro", StopReason::Completed),
    ] {
        store.start_task(&task(id, request)).unwrap();
        let mut last = step(id, 1, StepStatus::Final);
        last.content = format!("resposta {id}");
        store.append(&last).unwrap();
        store.finish_task(task(id, "").id, reason, START).unwrap();
    }
    // Reabrir não perde nada.
    assert_eq!(
        database.store().load(Database::session()).unwrap(),
        [
            past("primeiro", Some("resposta 1")),
            past("segundo", None),
            past("terceiro", Some("resposta 3")),
        ]
    );
    assert!(store.load(Database::other_session()).unwrap().is_empty());
}

#[test]
fn a_step_replaces_only_its_own_unknown_mark() {
    let database = Database::new("replace");
    let store = database.store();
    store.start_task(&task(1, "p")).unwrap();
    let mut running = step(1, 1, StepStatus::Unknown);
    running.action = Some(action(7));
    store.begin(&running).unwrap();
    assert_eq!(database.statuses(), ["unknown"]);

    let mut other = step(1, 1, StepStatus::Tool(ToolStatus::Ok));
    other.action = Some(action(8));
    assert!(store.append(&other).is_err());

    let mut done = other;
    done.action = Some(action(7));
    store.append(&done).unwrap();
    assert_eq!(database.statuses(), ["ok"]);
    done.status = StepStatus::Tool(ToolStatus::Error);
    assert!(store.append(&done).is_err(), "um passo concluído não muda");
    assert_eq!(database.statuses(), ["ok"]);
}

#[test]
fn a_crash_is_reported_once_and_closed() {
    let database = Database::new("crash");
    let store = database.store();
    store.start_task(&task(1, "terminada")).unwrap();
    store
        .finish_task(task(1, "").id, StopReason::Completed, START)
        .unwrap();
    store.start_task(&task(2, "parada pensando")).unwrap();
    store.start_task(&task(3, "parada agindo")).unwrap();
    let mut running = step(3, 1, StepStatus::Unknown);
    running.action = Some(action(7));
    store.begin(&running).unwrap();
    drop(store);

    let store = database.store();
    let found = store.close_interrupted(START).unwrap();
    let summary: Vec<_> = found
        .iter()
        .map(|task| (task.request.as_str(), task.action.clone()))
        .collect();
    let running = ("run_command".to_owned(), r#"{"n":7}"#.to_owned());
    assert_eq!(
        summary,
        [("parada pensando", None), ("parada agindo", Some(running))]
    );
    assert!(store.close_interrupted(START).unwrap().is_empty());
    // A marca fica: ninguém sabe o que aconteceu com aquela ação.
    assert_eq!(database.statuses(), ["unknown"]);
    assert_eq!(store.load(Database::session()).unwrap().len(), 3);
}

#[test]
fn failures_are_errors_and_not_silence() {
    let database = Database::new("failures");
    let store = database.store();
    assert!(
        store.append(&step(9, 1, StepStatus::Final)).is_err(),
        "sem tarefa"
    );
    let mut lost = task(1, "p");
    lost.session = Database::other_session();
    assert!(store.start_task(&lost).is_err(), "sem sessão");
    assert!(
        store
            .finish_task(task(1, "").id, StopReason::Completed, START)
            .is_err()
    );

    store.start_task(&task(1, "p")).unwrap();
    let finish = || store.finish_task(task(1, "").id, StopReason::Completed, START);
    finish().unwrap();
    assert!(finish().is_err(), "terminar duas vezes");
    database.sql(
        "CREATE TRIGGER cheio BEFORE INSERT ON agent_steps
         BEGIN SELECT RAISE(ABORT, 'disco cheio'); END;",
    );
    let error = store.append(&step(1, 1, StepStatus::Final)).unwrap_err();
    assert!(error.to_string().contains("disco cheio"));
}

#[test]
fn a_conversation_stays_until_the_user_deletes_it() {
    let database = Database::new("retention");
    let store = database.store();
    let much_later = Timestamp::from_millis(START.as_millis() + 5_000 * 86_400_000);
    let (session, empty) = (Database::session(), Database::other_session());
    store.create_session(empty, "/p", START).unwrap();
    store.start_task(&task(1, "p")).unwrap();
    store.append(&step(1, 1, StepStatus::Final)).unwrap();

    assert_eq!(store.delete_empty_before(START).unwrap(), 0, "nova demais");
    assert_eq!(store.delete_empty_before(much_later).unwrap(), 1);
    assert!(store.belongs_to(session, "/p").unwrap());

    assert!(!store.delete_session(session, "/outro").unwrap());
    assert!(store.delete_session(session, "/p").unwrap());
    assert!(!store.delete_session(session, "/p").unwrap());
    for table in ["agent_sessions", "agent_tasks", "agent_steps"] {
        assert_eq!(database.count(table), 0, "{table}");
    }
}

#[test]
fn conversations_are_listed_by_project_from_the_newest() {
    let database = Database::new("list");
    let store = database.store();
    let other = Database::other_session();
    store.create_session(other, "/p", START).unwrap();
    store.start_task(&task(1, "primeiro")).unwrap();
    store.start_task(&task(2, "segundo")).unwrap();
    let mut newest = task(3, "terceiro");
    newest.session = other;
    store.start_task(&newest).unwrap();

    let found = store.sessions("/p").unwrap();
    let titles: Vec<_> = found.iter().map(|one| one.title.as_str()).collect();
    assert_eq!(titles, ["terceiro", "primeiro"]);
    assert_eq!(found[1].id, Database::session().to_string());
    assert!(found[0].last_used > found[1].last_used);
    assert!(store.sessions("/outro").unwrap().is_empty());
    assert!(!store.belongs_to(other, "/outro").unwrap());
}

#[test]
fn the_user_says_if_the_result_helped() {
    let database = Database::new("rate");
    let store = database.store();
    let one = task(1, "p");
    store.start_task(&one).unwrap();
    assert!(store.rate(one.session, one.id, true).unwrap());
    // Mudar de ideia vale; opinar sobre outra conversa, não.
    assert!(store.rate(one.session, one.id, false).unwrap());
    assert!(!store.rate(Database::other_session(), one.id, true).unwrap());
    assert!(!store.rate(one.session, task(2, "").id, true).unwrap());
    assert_eq!(database.count("agent_tasks WHERE helped = 0"), 1);
}

#[test]
fn the_last_actions_of_each_request_are_loaded_in_order() {
    let database = Database::new("actions");
    let store = database.store();
    store.start_task(&task(1, "p")).unwrap();
    for n in 1..=8_u8 {
        let status = match n {
            6 => StepStatus::Tool(ToolStatus::Error),
            7 => StepStatus::Tool(ToolStatus::Denied),
            8 => StepStatus::Unknown,
            _ => StepStatus::Tool(ToolStatus::Ok),
        };
        let mut record = step(1, n.into(), status);
        record.action = Some(action(n));
        store.append(&record).unwrap();
    }
    let past = store.load(Database::session()).unwrap();
    let found: Vec<String> = past[0]
        .actions
        .iter()
        .map(|(proposal, status)| format!("{} {}", proposal.arguments.as_json(), status.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            r#"{"n":2} ok"#,
            r#"{"n":3} ok"#,
            r#"{"n":4} ok"#,
            r#"{"n":5} ok"#,
            r#"{"n":6} error"#,
            r#"{"n":7} denied"#,
        ]
    );
}

#[test]
fn an_episode_tells_what_was_done_and_how_it_ended() {
    let database = Database::new("episodes");
    let store = database.store();
    let current = Database::other_session();
    let acted = |task: u8, number: u32, id: u8, status, json: &str, content: &str| {
        let mut step = step(task, number, StepStatus::Tool(status));
        let mut action = action(id);
        action.proposal = ProposedAction::parse(json).unwrap();
        step.action = Some(action);
        step.content = content.to_owned();
        store.append(&step).unwrap();
    };
    let write = |path: &str| {
        format!(r#"{{"tool":"write_file","arguments":{{"path":"{path}","content":"x"}}}}"#)
    };
    let finish = |id: u8, reason| store.finish_task(task(id, "").id, reason, START).unwrap();

    store.start_task(&task(1, "faz a tela")).unwrap();
    acted(1, 1, 1, ToolStatus::Ok, &write("b,1.js"), "");
    acted(1, 2, 2, ToolStatus::Ok, &write("a.js"), "");
    acted(1, 3, 3, ToolStatus::Ok, &write("a.js"), "");
    acted(1, 4, 4, ToolStatus::Error, &write("negado.js"), "falhou");
    let mut last = step(1, 5, StepStatus::Final);
    last.content = "pronto".to_owned();
    store.append(&last).unwrap();
    finish(1, StopReason::Completed);
    assert!(
        store
            .rate(Database::session(), task(1, "").id, true)
            .unwrap()
    );
    // Só conversa, cancelada e ainda aberta: nenhuma ensina nada.
    store.start_task(&task(2, "oi")).unwrap();
    finish(2, StopReason::Completed);
    store.start_task(&task(3, "cancelada")).unwrap();
    acted(3, 1, 5, ToolStatus::Ok, &write("c.js"), "");
    finish(3, StopReason::Cancelled);
    store.start_task(&task(4, "aberta")).unwrap();
    acted(4, 1, 6, ToolStatus::Ok, &write("d.js"), "");

    let found = store.episodes("/p", current).unwrap();
    assert_eq!(found.len(), 1);
    let mut episode = found[0].clone();
    episode.changed.sort();
    assert_eq!(
        episode,
        Episode {
            request: "faz a tela".to_owned(),
            topic: "faz a tela".to_owned(),
            date: START.to_string()[..10].to_owned(),
            stop_reason: "completed".to_owned(),
            helped: Some(true),
            guess: None,
            ran: vec![],
            changed: vec!["a.js".to_owned(), "b,1.js".to_owned()],
            last_error: Some("falhou".to_owned()),
            answer: Some("pronto".to_owned()),
        }
    );
    assert!(store.episodes("/outro", current).unwrap().is_empty());
    assert!(
        store
            .episodes("/p", Database::session())
            .unwrap()
            .is_empty()
    );
    store.delete_session(Database::session(), "/p").unwrap();
    assert!(store.episodes("/p", current).unwrap().is_empty());
}

#[test]
fn a_task_is_guessed_from_what_happened_to_it() {
    let database = Database::new("guess");
    let store = database.store();
    let edit = r#"{"tool":"edit_file","arguments":{"path":"a.js","old":"x","new":"y"}}"#;
    let test = r#"{"tool":"run_command","arguments":{"program":"node","args":["--test","a b"]}}"#;
    let finished = |id: u8| Timestamp::from_millis(START.as_millis() + u64::from(id) * 10 + 5);
    let run = |id: u8, request: &str, actions: &[(&str, &str)]| {
        let mut record = task(id, request);
        record.started_at = Timestamp::from_millis(START.as_millis() + u64::from(id) * 10);
        store.start_task(&record).unwrap();
        for (number, (json, content)) in (1..).zip(actions) {
            let mut step = step(id, number, StepStatus::Tool(ToolStatus::Ok));
            let mut action = action(id * 10 + u8::try_from(number).unwrap());
            action.proposal = ProposedAction::parse(json).unwrap();
            step.action = Some(action);
            step.content = (*content).to_owned();
            store.append(&step).unwrap();
        }
        store
            .finish_task(record.id, StopReason::Completed, finished(id))
            .unwrap();
    };
    run(1, "muda e testa", &[(edit, ""), (test, "# tests 3")]);
    run(2, "testa e muda", &[(test, "# tests 3"), (edit, "")]);
    run(3, "nenhum teste", &[(edit, ""), (test, "# tests 0")]);
    run(4, "muda outra", &[(edit, ""), (test, "# tests 3")]);
    run(5, "não funcionou", &[]);
    run(6, "muda e desfaz", &[(edit, ""), (test, "# tests 3")]);
    assert!(store.mark_undone("/p", finished(6)).unwrap());
    assert!(!store.mark_undone("/outro", finished(1)).unwrap());

    let tasks = store.tasks(Database::session()).unwrap();
    let guesses: Vec<_> = tasks.iter().map(|(_, task)| task.guess).collect();
    assert_eq!(
        guesses,
        [Some(true), None, None, Some(false), None, Some(false)]
    );
    assert_eq!(tasks[0].0, task(1, "").id.to_string());
    let first = store.episode(task(1, "").id).unwrap().unwrap();
    assert_eq!(first.ran, ["node --test a b"]);
    assert_eq!(store.episode(task(5, "").id).unwrap(), None, "só conversa");
}
