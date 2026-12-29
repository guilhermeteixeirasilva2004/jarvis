use nexus_agent_core::{Agent, CancelToken, RequestTooLarge, TaskInput, TaskReport};
use nexus_kernel::SessionId;
use nexus_memory_core::{MemoryStore, relevant};

/// Vários pedidos na mesma sessão. Cada um leva a conversa anterior e as notas
/// que servem para ele.
pub struct Conversation<'a> {
    pub agent: Agent<'a>,
    pub session: SessionId,
    pub memory: &'a dyn MemoryStore,
    /// O que o modelo não tem como saber: a data muda no meio da conversa.
    pub facts: &'a dyn Fn() -> String,
    /// O que há no projeto agora: os pedidos anteriores podem ter mudado tudo.
    pub overview: &'a dyn Fn() -> String,
    /// Tarefas parecidas com o pedido, de outras conversas.
    pub past_tasks: &'a dyn Fn(&str) -> String,
    /// Pasta do projeto, já canônica: é ela que separa as notas.
    pub project: String,
}

impl Conversation<'_> {
    pub fn ask(&self, request: &str, cancel: &CancelToken) -> Result<TaskReport, RequestTooLarge> {
        // Nota ajuda, mas não é essencial: sem ela o pedido ainda pode dar certo.
        let notes = relevant(self.memory, request, &self.project).unwrap_or_else(|error| {
            tracing::warn!(%error, "continuing without notes");
            vec![]
        });
        let notes: Vec<String> = notes.into_iter().map(|note| note.text).collect();
        let input = TaskInput {
            session: self.session,
            request,
            facts: &(self.facts)(),
            project: &(self.overview)(),
            notes: &notes,
            past_tasks: &(self.past_tasks)(request),
        };
        match self.agent.run(input, cancel) {
            // É recusado antes de começar, então tentar de novo não repete nada.
            Err(RequestTooLarge) if !input.past_tasks.is_empty() => {
                let input = TaskInput {
                    past_tasks: "",
                    ..input
                };
                self.agent.run(input, cancel)
            }
            result => result,
        }
    }
}
