//! Sessões em um banco de verdade.

#[cfg(test)]
mod support {
    pub mod database;
}

use jarvis_agent_core::{PastTask, SessionStore, StepStatus, StopReason, ToolStatus};
use jarvis_kernel::Timestamp;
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
fn only_old_finished_tasks_are_deleted() {
    let database = Database::new("retention");
    let store = database.store();
    let after = |days: u64| Timestamp::from_millis(START.as_millis() + days * 86_400_000);
    for (id, finished) in [(1, Some(0)), (2, Some(10)), (3, None)] {
        store.start_task(&task(id, "p")).unwrap();
        store.append(&step(id, 1, StepStatus::Final)).unwrap();
        if let Some(days) = finished {
            store
                .finish_task(task(id, "").id, StopReason::Completed, after(days))
                .unwrap();
        }
    }
    assert_eq!(store.delete_before(after(5)).unwrap(), 1);
    assert_eq!(database.count("agent_tasks"), 2);
    assert_eq!(database.count("agent_steps"), 2);
    assert_eq!(database.count("agent_sessions"), 1);

    store.close_interrupted(after(10)).unwrap();
    assert_eq!(store.delete_before(after(20)).unwrap(), 2);
    assert_eq!(database.count("agent_sessions"), 0);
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
