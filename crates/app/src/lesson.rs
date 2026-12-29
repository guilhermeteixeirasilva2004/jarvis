use std::time::Duration;

use nexus_agent_core::{
    CallLimits, CancelToken, Episode, ModelError, ModelGateway, ModelOutput, ModelRequest,
    ModelRole, lesson_messages, read_lesson,
};
use nexus_memory_core::NoteText;

use crate::episodes::holds_secret;
use crate::screen::visible;

const TIME: Duration = Duration::from_secs(60);
const MAX_TOKENS: u32 = 200;

/// Uma lição da tarefa, para o usuário aprovar. `None` se não há o que guardar.
pub(crate) fn propose(
    model: &dyn ModelGateway,
    episode: &Episode,
    cancel: &CancelToken,
) -> Option<NoteText> {
    let _span = tracing::info_span!("lesson").entered();
    let (lesson, result) = ask(model, episode, cancel);
    metrics::counter!("nexus_lessons_total", "result" => result).increment(1);
    lesson
}

fn ask(
    model: &dyn ModelGateway,
    episode: &Episode,
    cancel: &CancelToken,
) -> (Option<NoteText>, &'static str) {
    if holds_secret(episode) {
        return (None, "secret");
    }
    let request = ModelRequest {
        role: ModelRole::Main,
        messages: &lesson_messages(episode),
        tools: &[],
        max_output_tokens: MAX_TOKENS,
    };
    let limits = CallLimits {
        cancel,
        time_left: TIME,
    };
    let answer = match model.complete(request, limits) {
        Ok(reply) => match reply.output {
            ModelOutput::Text(text) => text,
            ModelOutput::ToolCall { .. } => return (None, "invalid"),
        },
        Err(ModelError::Cancelled) => return (None, "cancelled"),
        Err(error) => {
            tracing::warn!(%error, "no lesson was proposed");
            return (None, "failed");
        }
    };
    let Some(lesson) = read_lesson(&answer) else {
        return (None, "nothing");
    };
    // O que se aprova tem de ser o que se vê.
    match NoteText::parse(lesson) {
        Ok(text) if visible(text.as_str(), "") == text.as_str() => (Some(text), "proposed"),
        _ => (None, "invalid"),
    }
}
