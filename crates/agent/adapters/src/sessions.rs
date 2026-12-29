use std::path::Path;
use std::time::{Duration, Instant};

use nexus_agent_core::{
    PastTask, ProposedAction, SessionStore, StepRecord, StopReason, StoreError, TaskRecord,
    ToolStatus,
};
use nexus_kernel::{SessionId, TaskId, Timestamp};
use rusqlite::{Connection, OpenFlags, params};

/// Tabelas deste módulo: `docs/DADOS.md`, seção 2. Quem aplica é o `app`, junto
/// com as dos outros módulos.
pub const SESSIONS_SCHEMA: &str = "
CREATE TABLE agent_sessions (
  id          TEXT PRIMARY KEY,
  workspace   TEXT NOT NULL,
  created_at  TEXT NOT NULL
) STRICT;

CREATE TABLE agent_tasks (
  id          TEXT PRIMARY KEY,
  session_id  TEXT NOT NULL REFERENCES agent_sessions(id) ON DELETE CASCADE,
  request     TEXT NOT NULL,
  model       TEXT NOT NULL,
  prompt_version TEXT NOT NULL,
  stop_reason TEXT CHECK (stop_reason IN ('completed','step_limit','time_limit','no_progress',
              'invalid_output','model_unavailable','denied','cancelled','internal_error')),
  started_at  TEXT NOT NULL,
  finished_at TEXT
) STRICT;
CREATE INDEX agent_tasks_session ON agent_tasks(session_id, started_at);

CREATE TABLE agent_steps (
  task_id     TEXT NOT NULL REFERENCES agent_tasks(id) ON DELETE CASCADE,
  step        INTEGER NOT NULL CHECK (step >= 1),
  action_id   TEXT UNIQUE,
  tool        TEXT,
  arguments   TEXT CHECK (arguments IS NULL OR json_valid(arguments)),
  status      TEXT NOT NULL CHECK (status IN ('ok','error','denied','unknown','final')),
  content     TEXT NOT NULL,
  artifact    TEXT,
  tokens_in   INTEGER NOT NULL DEFAULT 0,
  tokens_out  INTEGER NOT NULL DEFAULT 0,
  duration_ms INTEGER NOT NULL,
  PRIMARY KEY (task_id, step)
) STRICT;
";

/// O que o usuário achou do resultado: 1 serviu, 0 não serviu.
pub const FEEDBACK_SCHEMA: &str =
    "ALTER TABLE agent_tasks ADD COLUMN helped INTEGER CHECK (helped IN (0, 1));";

/// O usuário voltou atrás em algo que a tarefa mudou.
pub const UNDONE_SCHEMA: &str = "ALTER TABLE agent_tasks ADD COLUMN undone INTEGER NOT NULL DEFAULT 0 CHECK (undone IN (0, 1));";

/// Pedidos anteriores que se lê de uma sessão. O contexto corta mais, se
/// precisar.
pub(crate) const MAX_PAST_TASKS: u32 = 50;
/// Ações lembradas de cada pedido anterior.
const MAX_PAST_ACTIONS: u32 = 6;
const MAX_LISTED_SESSIONS: u32 = 100;

#[derive(Debug, thiserror::Error)]
#[error("falha no banco de sessões: {0}")]
pub struct SessionError(#[from] rusqlite::Error);

/// Tarefa que estava aberta quando o Nexus caiu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interrupted {
    pub task: String,
    pub request: String,
    /// Ferramenta e argumentos da ação que pode ou não ter acontecido.
    pub action: Option<(String, String)>,
}

/// Uma conversa que pode ser retomada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSummary {
    pub id: String,
    /// O primeiro pedido.
    pub title: String,
    /// Quando começou o último pedido.
    pub last_used: String,
}

pub struct SqliteSessionStore {
    pub(crate) connection: Connection,
    model: String,
}

pub(crate) fn timed<T>(
    operation: &'static str,
    run: impl FnOnce() -> rusqlite::Result<T>,
) -> rusqlite::Result<T> {
    let started = Instant::now();
    let result = run();
    metrics::histogram!("nexus_db_query_duration_seconds", "operation" => operation)
        .record(started.elapsed().as_secs_f64());
    result
}

impl SqliteSessionStore {
    /// O banco já precisa existir, com as tabelas criadas. `model` é o nome que
    /// fica salvo em cada tarefa.
    pub fn open(path: &Path, model: String) -> Result<Self, SessionError> {
        let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        // `FULL`: o que foi confirmado resiste até a uma queda de energia.
        connection.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA synchronous = FULL;
             PRAGMA secure_delete = ON;
             PRAGMA trusted_schema = OFF;",
        )?;
        Ok(Self { connection, model })
    }

    pub fn create_session(
        &self,
        id: SessionId,
        workspace: &str,
        at: Timestamp,
    ) -> Result<(), SessionError> {
        timed("create_session", || {
            self.connection.execute(
                "INSERT INTO agent_sessions (id, workspace, created_at) VALUES (?1, ?2, ?3)",
                params![id.to_string(), workspace, at.to_string()],
            )
        })?;
        Ok(())
    }

    /// As conversas de um projeto com pelo menos um pedido, da mais recente à mais
    /// antiga.
    pub fn sessions(&self, workspace: &str) -> Result<Vec<SessionSummary>, SessionError> {
        let found = timed("list_sessions", || {
            // Com `min` ou `max` sozinhos, o SQLite tira as outras colunas da mesma
            // linha; com os dois, não. Por isso o título vem em uma subconsulta.
            let mut statement = self.connection.prepare(
                "SELECT session.id,
                        (SELECT request FROM agent_tasks WHERE session_id = session.id
                         ORDER BY started_at, id LIMIT 1),
                        max(task.started_at) AS last_used
                 FROM agent_sessions AS session
                 JOIN agent_tasks AS task ON task.session_id = session.id
                 WHERE session.workspace = ?1
                 GROUP BY session.id
                 ORDER BY last_used DESC, session.id DESC
                 LIMIT ?2",
            )?;
            let rows = statement.query_map(params![workspace, MAX_LISTED_SESSIONS], |row| {
                Ok(SessionSummary {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    last_used: row.get(2)?,
                })
            })?;
            rows.collect()
        })?;
        Ok(found)
    }

    /// Uma conversa só continua no projeto em que começou.
    pub fn belongs_to(&self, session: SessionId, workspace: &str) -> Result<bool, SessionError> {
        let found = timed("find_session", || {
            self.connection.query_row(
                "SELECT EXISTS (SELECT 1 FROM agent_sessions WHERE id = ?1 AND workspace = ?2)",
                params![session.to_string(), workspace],
                |row| row.get(0),
            )
        })?;
        Ok(found)
    }

    /// Encerra o que uma queda deixou aberto e diz o que era. Só pode ser
    /// chamado quando nenhuma tarefa está em andamento.
    pub fn close_interrupted(&self, at: Timestamp) -> Result<Vec<Interrupted>, SessionError> {
        let found = timed("close_interrupted", || {
            let transaction = self.connection.unchecked_transaction()?;
            let found = {
                let mut statement = transaction.prepare(
                    "SELECT task.id, task.request, step.tool, step.arguments
                     FROM agent_tasks AS task
                     LEFT JOIN agent_steps AS step
                       ON step.task_id = task.id AND step.status = 'unknown'
                     WHERE task.finished_at IS NULL
                     ORDER BY task.started_at, task.id",
                )?;
                let rows = statement.query_map([], |row| {
                    let tool: Option<String> = row.get(2)?;
                    let arguments: Option<String> = row.get(3)?;
                    Ok(Interrupted {
                        task: row.get(0)?,
                        request: row.get(1)?,
                        action: tool.zip(arguments),
                    })
                })?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            };
            transaction.execute(
                "UPDATE agent_tasks SET stop_reason = ?1, finished_at = ?2
                 WHERE finished_at IS NULL",
                params![StopReason::InternalError.as_str(), at.to_string()],
            )?;
            transaction.commit()?;
            Ok(found)
        })?;
        Ok(found)
    }

    /// Guarda se o resultado serviu. `false` se a tarefa não é desta conversa.
    pub fn rate(
        &self,
        session: SessionId,
        task: TaskId,
        helped: bool,
    ) -> Result<bool, SessionError> {
        let changed = timed("rate_task", || {
            self.connection.execute(
                "UPDATE agent_tasks SET helped = ?3 WHERE id = ?1 AND session_id = ?2",
                params![task.to_string(), session.to_string(), helped],
            )
        })?;
        Ok(changed == 1)
    }

    /// Anota que algo feito neste instante foi desfeito. `false` se nenhuma tarefa
    /// do projeto estava em andamento nele.
    pub fn mark_undone(&self, workspace: &str, at: Timestamp) -> Result<bool, SessionError> {
        let changed = timed("mark_undone", || {
            self.connection.execute(
                "UPDATE agent_tasks SET undone = 1
                 WHERE started_at <= ?2 AND finished_at >= ?2
                   AND session_id IN (SELECT id FROM agent_sessions WHERE workspace = ?1)",
                params![workspace, at.to_string()],
            )
        })?;
        Ok(changed > 0)
    }

    /// Apaga uma conversa do projeto, com tudo que ela guardou. `false` se não existe.
    pub fn delete_session(
        &self,
        session: SessionId,
        workspace: &str,
    ) -> Result<bool, SessionError> {
        let changed = timed("delete_session", || {
            self.connection.execute(
                "DELETE FROM agent_sessions WHERE id = ?1 AND workspace = ?2",
                params![session.to_string(), workspace],
            )
        })?;
        Ok(changed == 1)
    }

    /// Apaga as conversas em que nada foi pedido, criadas antes de `cutoff`. As
    /// outras só o usuário apaga.
    pub fn delete_empty_before(&self, cutoff: Timestamp) -> Result<usize, SessionError> {
        let deleted = timed("delete_empty", || {
            self.connection.execute(
                "DELETE FROM agent_sessions
                 WHERE created_at < ?1
                   AND NOT EXISTS (SELECT 1 FROM agent_tasks WHERE session_id = agent_sessions.id)",
                params![cutoff.to_string()],
            )
        })?;
        Ok(deleted)
    }

    /// As últimas ações com resultado, na ordem em que aconteceram.
    fn past_actions(&self, task: &str) -> rusqlite::Result<Vec<(ProposedAction, ToolStatus)>> {
        let mut statement = self.connection.prepare(
            "SELECT json_object('tool', tool, 'arguments', json(arguments)), status
             FROM agent_steps
             WHERE task_id = ?1 AND tool IS NOT NULL AND status IN ('ok', 'error', 'denied')
             ORDER BY step DESC LIMIT ?2",
        )?;
        let rows = statement.query_map(params![task, MAX_PAST_ACTIONS], |row| {
            let status = match row.get::<_, String>(1)?.as_str() {
                "ok" => ToolStatus::Ok,
                "denied" => ToolStatus::Denied,
                _ => ToolStatus::Error,
            };
            Ok((row.get::<_, String>(0)?, status))
        })?;
        let mut actions = Vec::new();
        for row in rows {
            let (json, status) = row?;
            // Um registro que não se entende mais fica fora do contexto.
            if let Ok(proposal) = ProposedAction::parse(&json) {
                actions.push((proposal, status));
            }
        }
        actions.reverse();
        Ok(actions)
    }

    /// Grava o passo, ou completa o que `begin` deixou como `unknown`. Um passo
    /// concluído nunca é trocado.
    fn write_step(&self, step: &StepRecord) -> rusqlite::Result<usize> {
        let action = step.action.as_ref();
        self.connection.execute(
            "INSERT INTO agent_steps
             (task_id, step, action_id, tool, arguments, status, content, artifact,
              tokens_in, tokens_out, duration_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT (task_id, step) DO UPDATE SET
               status = excluded.status, content = excluded.content,
               artifact = excluded.artifact, duration_ms = excluded.duration_ms
             WHERE agent_steps.status = 'unknown' AND agent_steps.action_id = excluded.action_id",
            params![
                step.task.to_string(),
                step.step,
                action.map(|action| action.id.to_string()),
                action.map(|action| action.proposal.tool.as_str().to_owned()),
                action.map(|action| action.proposal.arguments.as_json()),
                step.status.as_str(),
                step.content,
                step.artifact,
                step.usage.input_tokens,
                step.usage.output_tokens,
                i64::try_from(step.duration.as_millis()).unwrap_or(i64::MAX),
            ],
        )
    }
}

/// Gravar tem de mudar exatamente uma linha.
fn exactly_one(result: rusqlite::Result<usize>) -> Result<(), StoreError> {
    match result {
        Ok(1) => Ok(()),
        Ok(changed) => Err(StoreError(format!("{changed} rows changed instead of 1"))),
        Err(error) => Err(StoreError(error.to_string())),
    }
}

impl SessionStore for SqliteSessionStore {
    fn load(&self, session: SessionId) -> Result<Vec<PastTask>, StoreError> {
        timed("load_session", || {
            let mut statement = self.connection.prepare(
                "SELECT task.id, task.request, step.content
                 FROM agent_tasks AS task
                 LEFT JOIN agent_steps AS step
                   ON step.task_id = task.id AND step.status = 'final'
                      AND task.stop_reason = 'completed'
                 WHERE task.session_id = ?1
                 ORDER BY task.started_at DESC, task.id DESC
                 LIMIT ?2",
            )?;
            let rows =
                statement.query_map(params![session.to_string(), MAX_PAST_TASKS], |row| {
                    Ok(PastTask {
                        actions: self.past_actions(&row.get::<_, String>(0)?)?,
                        request: row.get(1)?,
                        answer: row.get(2)?,
                    })
                })?;
            let mut tasks = rows.collect::<rusqlite::Result<Vec<_>>>()?;
            tasks.reverse();
            Ok(tasks)
        })
        .map_err(|error| StoreError(error.to_string()))
    }

    fn start_task(&self, task: &TaskRecord) -> Result<(), StoreError> {
        exactly_one(timed("start_task", || {
            self.connection.execute(
                "INSERT INTO agent_tasks
                 (id, session_id, request, model, prompt_version, started_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    task.id.to_string(),
                    task.session.to_string(),
                    task.request,
                    self.model,
                    task.prompt_version,
                    task.started_at.to_string(),
                ],
            )
        }))
    }

    fn begin(&self, step: &StepRecord) -> Result<(), StoreError> {
        exactly_one(timed("begin_step", || self.write_step(step)))
    }

    fn append(&self, step: &StepRecord) -> Result<(), StoreError> {
        exactly_one(timed("append_step", || self.write_step(step)))
    }

    fn finish_task(
        &self,
        task: TaskId,
        reason: StopReason,
        at: Timestamp,
    ) -> Result<(), StoreError> {
        exactly_one(timed("finish_task", || {
            self.connection.execute(
                "UPDATE agent_tasks SET stop_reason = ?2, finished_at = ?3
                 WHERE id = ?1 AND finished_at IS NULL",
                params![task.to_string(), reason.as_str(), at.to_string()],
            )
        }))
    }
}
