use nexus_agent_adapters::SqliteSessionStore;
use nexus_agent_core::{Episode, similar};
use nexus_kernel::SessionId;
use nexus_memory_core::looks_like_secret;

/// Cerca de 1.500 tokens, a 3 bytes por token.
const MAX_BYTES: usize = 4_500;

/// Texto com as tarefas passadas que ajudam neste pedido. Vazio se não houver.
pub fn past_tasks(
    store: &SqliteSessionStore,
    workspace: &str,
    current: SessionId,
    request: &str,
) -> String {
    // Lembrar ajuda, mas não é essencial: sem isso o pedido ainda pode dar certo.
    let past = store
        .episodes(workspace, current)
        .unwrap_or_else(|error| {
            tracing::warn!(%error, "continuing without past tasks");
            vec![]
        })
        .into_iter()
        .filter(|episode| !holds_secret(episode))
        .collect();
    let mut text = String::new();
    for episode in similar(request, past) {
        let rendered = episode.render();
        if text.len() + rendered.len() > MAX_BYTES {
            break;
        }
        text.push_str(&rendered);
        let rating = match episode.helped {
            Some(true) => "helped",
            Some(false) => "did_not_help",
            None if episode.guess.is_some() => "guessed",
            None => "unrated",
        };
        metrics::counter!("nexus_memory_past_tasks_used_total", "rating" => rating).increment(1);
    }
    text
}

/// O texto inteiro, e não o cortado: um corte pode esconder o começo da chave.
pub(crate) fn holds_secret(episode: &Episode) -> bool {
    [&episode.request, &episode.topic]
        .into_iter()
        .chain(&episode.changed)
        .chain(&episode.ran)
        .chain(&episode.last_error)
        .chain(&episode.answer)
        .any(|text| looks_like_secret(text))
}
