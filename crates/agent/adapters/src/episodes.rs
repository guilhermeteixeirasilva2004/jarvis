//! Tarefas de um projeto como o usuário e o modelo as lembram, tiradas das
//! conversas guardadas.

use nexus_agent_core::{Episode, Signs, guess};
use nexus_kernel::{SessionId, TaskId};
use rusqlite::{Params, Row, params};

use crate::SqliteSessionStore;
use crate::sessions::{MAX_PAST_TASKS, SessionError, timed};

/// Quantas tarefas se comparam com o pedido, das mais novas.
const MAX_CANDIDATES: u32 = 500;

/// As listas vêm em JSON: um caminho pode ter qualquer separador. Rodar algo sem
/// saída ou sem nenhum teste não prova que a mudança funciona.
const EPISODE: &str = "
SELECT task.id, task.request, substr(task.started_at, 1, 10) AS date,
       coalesce(task.stop_reason, '') AS stop_reason, task.helped, task.undone,
       (SELECT request FROM agent_tasks WHERE session_id = task.session_id
        ORDER BY started_at, id LIMIT 1) AS topic,
       (SELECT request FROM agent_tasks AS next WHERE next.session_id = task.session_id
          AND (next.started_at, next.id) > (task.started_at, task.id)
        ORDER BY next.started_at, next.id LIMIT 1) AS next_request,
       (SELECT json_group_array(DISTINCT json_extract(arguments, '$.path')) FROM agent_steps
        WHERE task_id = task.id AND status = 'ok'
          AND tool IN ('write_file', 'edit_file')) AS changed,
       (SELECT json_group_array(DISTINCT json_extract(arguments, '$.program') || ' ' ||
                 coalesce((SELECT group_concat(value, ' ')
                           FROM json_each(arguments, '$.args')), ''))
        FROM agent_steps
        WHERE task_id = task.id AND status = 'ok' AND tool = 'run_command') AS ran,
       EXISTS (SELECT 1 FROM agent_steps AS run
               WHERE run.task_id = task.id AND run.status = 'ok' AND run.tool = 'run_command'
                 AND run.content NOT LIKE 'the program wrote nothing%'
                 AND run.content NOT LIKE '%running 0 tests%'
                 AND run.content NOT LIKE '%Ran 0 tests%'
                 AND run.content NOT LIKE '% tests 0%'
                 AND run.content NOT LIKE '%[no test files]%'
                 AND run.step > (SELECT max(step) FROM agent_steps
                                 WHERE task_id = task.id AND status = 'ok'
                                   AND tool IN ('write_file', 'edit_file'))) AS verified,
       (SELECT substr(content, 1, 1000) FROM agent_steps
        WHERE task_id = task.id AND status = 'error' AND tool IS NOT NULL
        ORDER BY step DESC LIMIT 1) AS last_error,
       (SELECT content FROM agent_steps
        WHERE task_id = task.id AND status = 'final' AND task.stop_reason = 'completed'
        ORDER BY step DESC LIMIT 1) AS answer
FROM agent_tasks AS task
JOIN agent_sessions AS session ON session.id = task.session_id
WHERE ";

/// A tarefa chegou a usar alguma ferramenta?
const ACTED: &str =
    "EXISTS (SELECT 1 FROM agent_steps WHERE task_id = task.id AND tool IS NOT NULL)";

impl SqliteSessionStore {
    /// As de outras conversas em que algo foi feito, da mais nova para a mais
    /// antiga. As que pararam por falha do Nexus ou por Ctrl+C não ensinam nada.
    pub fn episodes(
        &self,
        workspace: &str,
        current: SessionId,
    ) -> Result<Vec<Episode>, SessionError> {
        let found = self.read_episodes(
            "list_episodes",
            &format!(
                "session.workspace = ?1 AND session.id <> ?2
                 AND task.stop_reason IN ('completed', 'step_limit', 'time_limit', 'no_progress')
                 AND {ACTED}
                 ORDER BY task.started_at DESC, task.id DESC LIMIT ?3"
            ),
            params![workspace, current.to_string(), MAX_CANDIDATES],
        )?;
        Ok(found.into_iter().map(|(_, episode)| episode).collect())
    }

    /// Todas de uma conversa, na ordem em que aconteceram, com o número de cada.
    pub fn tasks(&self, session: SessionId) -> Result<Vec<(String, Episode)>, SessionError> {
        let mut found = self.read_episodes(
            "list_tasks",
            "session.id = ?1 ORDER BY task.started_at DESC, task.id DESC LIMIT ?2",
            params![session.to_string(), MAX_PAST_TASKS],
        )?;
        found.reverse();
        Ok(found)
    }

    /// `None` se ela não existe ou não chegou a fazer nada.
    pub fn episode(&self, task: TaskId) -> Result<Option<Episode>, SessionError> {
        let found = self.read_episodes(
            "find_episode",
            &format!("task.id = ?1 AND {ACTED}"),
            params![task.to_string()],
        )?;
        Ok(found.into_iter().next().map(|(_, episode)| episode))
    }

    fn read_episodes(
        &self,
        operation: &'static str,
        filter: &str,
        params: impl Params,
    ) -> Result<Vec<(String, Episode)>, SessionError> {
        let found = timed(operation, || {
            let mut statement = self.connection.prepare(&format!("{EPISODE}{filter}"))?;
            let rows = statement.query_map(params, read_episode)?;
            rows.collect()
        })?;
        Ok(found)
    }
}

fn read_episode(row: &Row<'_>) -> rusqlite::Result<(String, Episode)> {
    let list = |name: &str| -> rusqlite::Result<Vec<String>> {
        // Um argumento estranho vira `null`: a lista toda fica de fora.
        Ok(serde_json::from_str(&row.get::<_, String>(name)?).unwrap_or_default())
    };
    let stop_reason: String = row.get("stop_reason")?;
    let next_request: Option<String> = row.get("next_request")?;
    let guess = guess(Signs {
        stop_reason: &stop_reason,
        undone: row.get("undone")?,
        verified: row.get("verified")?,
        next_request: next_request.as_deref(),
    });
    let episode = Episode {
        request: row.get("request")?,
        topic: row.get("topic")?,
        date: row.get("date")?,
        stop_reason,
        helped: row.get("helped")?,
        guess,
        changed: list("changed")?,
        ran: list("ran")?,
        last_error: row.get("last_error")?,
        answer: row.get("answer")?,
    };
    Ok((row.get("id")?, episode))
}
