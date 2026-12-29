//! Tarefas passadas de um projeto, tiradas das conversas guardadas.

use nexus_agent_core::Episode;
use nexus_kernel::SessionId;
use rusqlite::{Row, params};

use crate::SqliteSessionStore;
use crate::sessions::{SessionError, timed};

/// Quantas tarefas se comparam com o pedido, das mais novas.
const MAX_CANDIDATES: u32 = 500;
/// Separa os caminhos em uma coluna só. Não aparece em nome de arquivo comum.
const SEPARATOR: char = '\n';

impl SqliteSessionStore {
    /// As de outras conversas em que algo foi feito, da mais nova para a mais
    /// antiga. As que pararam por falha do Nexus ou por Ctrl+C não ensinam nada.
    pub fn episodes(
        &self,
        workspace: &str,
        current: SessionId,
    ) -> Result<Vec<Episode>, SessionError> {
        let found = timed("list_episodes", || {
            let mut statement = self.connection.prepare(
                "SELECT task.request, substr(task.started_at, 1, 10), task.stop_reason, task.helped,
                        (SELECT request FROM agent_tasks WHERE session_id = task.session_id
                         ORDER BY started_at, id LIMIT 1),
                        (SELECT group_concat(DISTINCT json_extract(arguments, '$.path') || char(10))
                         FROM agent_steps
                         WHERE task_id = task.id AND status = 'ok'
                           AND tool IN ('write_file', 'edit_file')),
                        (SELECT substr(content, 1, 1000) FROM agent_steps
                         WHERE task_id = task.id AND status = 'error' AND tool IS NOT NULL
                         ORDER BY step DESC LIMIT 1),
                        (SELECT substr(content, 1, 2000) FROM agent_steps
                         WHERE task_id = task.id AND status = 'final'
                           AND task.stop_reason = 'completed'
                         ORDER BY step DESC LIMIT 1)
                 FROM agent_tasks AS task
                 JOIN agent_sessions AS session ON session.id = task.session_id
                 WHERE session.workspace = ?1 AND session.id <> ?2
                   AND task.stop_reason IN ('completed', 'step_limit', 'time_limit', 'no_progress')
                   AND EXISTS (SELECT 1 FROM agent_steps
                               WHERE task_id = task.id AND tool IS NOT NULL)
                 ORDER BY task.started_at DESC, task.id DESC
                 LIMIT ?3",
            )?;
            let rows = statement.query_map(
                params![workspace, current.to_string(), MAX_CANDIDATES],
                read_episode,
            )?;
            rows.collect()
        })?;
        Ok(found)
    }
}

fn read_episode(row: &Row<'_>) -> rusqlite::Result<Episode> {
    let changed: Option<String> = row.get(5)?;
    Ok(Episode {
        request: row.get(0)?,
        date: row.get(1)?,
        stop_reason: row.get(2)?,
        helped: row.get(3)?,
        topic: row.get(4)?,
        changed: changed
            .unwrap_or_default()
            .split(SEPARATOR)
            .map(|path| path.trim_start_matches(',').to_owned())
            .filter(|path| !path.is_empty())
            .collect(),
        last_error: row.get(6)?,
        answer: row.get(7)?,
    })
}
