use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nexus_agent_adapters::{FEEDBACK_SCHEMA, SESSIONS_SCHEMA, SqliteSessionStore, UNDONE_SCHEMA};
use nexus_agent_core::{
    Action, PROMPT_VERSION, ProposedAction, StepRecord, StepStatus, TaskRecord, Usage,
};
use nexus_kernel::{ActionId, SessionId, TaskId, Timestamp};
use rusqlite::Connection;

const START: Timestamp = Timestamp::from_millis(1_798_416_000_000);

pub struct Database(PathBuf);

pub fn task(id: u8, request: &str) -> TaskRecord {
    TaskRecord {
        id: TaskId::from_parts(START, [id; 10]),
        session: Database::session(),
        request: request.to_owned(),
        prompt_version: PROMPT_VERSION,
        started_at: Timestamp::from_millis(START.as_millis() + u64::from(id)),
    }
}

pub fn action(id: u8) -> Action {
    let json = format!(r#"{{"tool":"run_command","arguments":{{"n":{id}}}}}"#);
    Action {
        id: ActionId::from_parts(START, [id; 10]),
        task: TaskId::from_parts(START, [1; 10]),
        step: 1,
        proposal: ProposedAction::parse(&json).unwrap(),
    }
}

pub fn step(task: u8, step: u32, status: StepStatus) -> StepRecord {
    StepRecord {
        task: TaskId::from_parts(START, [task; 10]),
        step,
        action: None,
        status,
        content: String::new(),
        artifact: None,
        usage: Usage::default(),
        duration: Duration::from_millis(5),
    }
}

impl Database {
    pub fn new(test: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("sessions_{test}.db"));
        let _ = fs::remove_file(&path);
        let database = Self(path);
        database.sql(SESSIONS_SCHEMA);
        database.sql(FEEDBACK_SCHEMA);
        database.sql(UNDONE_SCHEMA);
        database
            .store()
            .create_session(Self::session(), "/p", START)
            .unwrap();
        database
    }

    pub fn session() -> SessionId {
        SessionId::from_parts(START, [1; 10])
    }

    pub fn other_session() -> SessionId {
        SessionId::from_parts(START, [2; 10])
    }

    pub fn store(&self) -> SqliteSessionStore {
        SqliteSessionStore::open(&self.0, "modelo".to_owned()).unwrap()
    }

    pub fn sql(&self, command: &str) {
        Connection::open(&self.0)
            .unwrap()
            .execute_batch(command)
            .unwrap();
    }

    pub fn count(&self, table: &str) -> i64 {
        Connection::open(&self.0)
            .unwrap()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
    }

    pub fn statuses(&self) -> Vec<String> {
        let connection = Connection::open(&self.0).unwrap();
        let mut statement = connection
            .prepare("SELECT status FROM agent_steps ORDER BY task_id, step")
            .unwrap();
        let rows = statement.query_map([], |row| row.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    }
}
