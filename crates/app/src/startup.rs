//! O que acontece com os dados antigos a cada partida, antes de qualquer tarefa.

use std::io;

use nexus_agent_adapters::{Interrupted, SessionError, SqliteSessionStore};
use nexus_kernel::{Clock, Timestamp};
use nexus_policy_core::escape_for_terminal;
use nexus_tools_adapters::{Artifacts, History};

use crate::paths::Paths;

// Prazos de `docs/DADOS.md`, seção 4.
/// Uma conversa vazia pode ser a de uma janela aberta há pouco.
const EMPTY_SESSION_DAYS: u64 = 1;
const ARTIFACT_DAYS: u64 = 14;
const SNAPSHOT_DAYS: u64 = 30;
const MAX_SNAPSHOT_BYTES: u64 = 5 * 1024 * 1024 * 1024;
/// Quanto dos argumentos de uma ação aparece no aviso.
const MAX_SHOWN: usize = 300;

/// Encerra o que uma queda deixou aberto. Só com a auditoria aberta: a trava
/// dela garante que não há outra tarefa em andamento.
pub fn recover(
    store: &SqliteSessionStore,
    clock: &dyn Clock,
) -> Result<Vec<Interrupted>, SessionError> {
    let interrupted = store.close_interrupted(clock.now())?;
    for task in &interrupted {
        tracing::warn!(
            task_id = task.task,
            action_pending = task.action.is_some(),
            "task was interrupted"
        );
    }
    Ok(interrupted)
}

/// Aviso para quem usa. O Nexus nunca repete a ação sozinho.
#[must_use]
pub fn warning(task: &Interrupted) -> String {
    let shown = |text: &str| {
        let short: String = text.chars().take(MAX_SHOWN).collect();
        let cut = if short.len() < text.len() { "…" } else { "" };
        escape_for_terminal(&short) + cut
    };
    let request = shown(&task.request);
    match &task.action {
        None => {
            format!("A tarefa \"{request}\" foi interrompida. Nenhuma ação estava em andamento.")
        }
        Some((tool, arguments)) => format!(
            "A tarefa \"{request}\" foi interrompida no meio de uma ação, que pode ou não ter \
             acontecido. Confira antes de pedir de novo: {} {}",
            shown(tool),
            shown(arguments)
        ),
    }
}

/// Apaga o que venceu. Uma falha não impede o Nexus de iniciar: a próxima
/// partida tenta de novo.
pub fn delete_expired(paths: &Paths, store: &SqliteSessionStore, now: Timestamp) {
    let files = |deleted: io::Result<usize>| deleted.map_err(|error| error.to_string());
    let results = [
        (
            "empty_sessions",
            store
                .delete_empty_before(now.minus_days(EMPTY_SESSION_DAYS))
                .map_err(|error| error.to_string()),
        ),
        (
            "artifacts",
            files(
                Artifacts::open(&paths.artifacts)
                    .and_then(|dir| dir.delete_before(now.minus_days(ARTIFACT_DAYS))),
            ),
        ),
        (
            "snapshots",
            files(History::open(&paths.snapshots).and_then(|history| {
                history.prune(now.minus_days(SNAPSHOT_DAYS), MAX_SNAPSHOT_BYTES)
            })),
        ),
    ];
    for (kind, result) in results {
        match result {
            Ok(0) => {}
            Ok(deleted) => tracing::info!(kind, deleted, "expired data deleted"),
            Err(error) => tracing::warn!(kind, error, "expired data could not be deleted"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_warning_shows_the_action_without_trusting_it() {
        let mut task = Interrupted {
            task: "t".to_owned(),
            request: "arruma".to_owned(),
            action: None,
        };
        assert!(warning(&task).contains("Nenhuma ação"));
        task.action = Some((
            "run_command".to_owned(),
            "\u{1b}[2J".to_owned() + &"x".repeat(900),
        ));
        let text = warning(&task);
        assert!(text.contains("pode ou não ter acontecido"));
        assert!(text.contains("run_command \\u{1b}[2J"));
        assert!(text.ends_with('…') && !text.contains('\u{1b}'));
    }
}
