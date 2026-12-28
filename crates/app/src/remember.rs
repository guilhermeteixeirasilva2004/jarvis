use jarvis_kernel::{Clock, Effect, ErrorCode, ToolError, ToolNameError};
use jarvis_memory_core::{MemoryStore, NewNote, NoteText, Source};
use jarvis_tools_core::{Authorized, RunLimits, Tool, ToolDefinition, ToolFailure, ToolOutput};
use serde::Deserialize;

/// Guarda uma nota, sempre no projeto atual. Nota global só quem cria é você.
pub struct Remember<'a> {
    definition: ToolDefinition,
    store: &'a dyn MemoryStore,
    clock: &'a dyn Clock,
    project: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    text: String,
}

fn invalid(message: impl ToString) -> ToolError {
    ToolError {
        code: ErrorCode::InvalidArguments,
        message: message.to_string(),
    }
}

impl<'a> Remember<'a> {
    pub fn new(
        store: &'a dyn MemoryStore,
        clock: &'a dyn Clock,
        project: String,
    ) -> Result<Self, ToolNameError> {
        Ok(Self {
            definition: ToolDefinition {
                name: "remember".parse()?,
                description: "Save one short fact about this project for future conversations. \
                              Use only when the user asks you to remember something. \
                              Never save secrets."
                    .to_owned(),
                input_schema: r#"{"type":"object","properties":{"text":{"type":"string"}},"required":["text"],"additionalProperties":false}"#
                    .to_owned(),
            },
            store,
            clock,
            project,
        })
    }
}

impl Tool for Remember<'_> {
    fn definition(&self) -> &ToolDefinition {
        &self.definition
    }

    fn effects(&self, arguments: &str) -> Result<Vec<Effect>, ToolError> {
        let Arguments { text } = serde_json::from_str(arguments).map_err(invalid)?;
        let text = NoteText::parse(&text).map_err(invalid)?;
        Ok(vec![Effect::SaveNote(text.to_string())])
    }

    fn run(&self, action: Authorized<'_>, _: RunLimits<'_>) -> Result<ToolOutput, ToolFailure> {
        // O texto gravado é o que foi mostrado e aprovado.
        let [Effect::SaveNote(text)] = action.effects() else {
            return Err(invalid("expected one note").into());
        };
        let note = NewNote {
            project: Some(self.project.clone()),
            text: NoteText::parse(text).map_err(invalid)?,
            source: Source::Agent,
            at: self.clock.now(),
        };
        let id = self.store.save(&note).map_err(|error| ToolError {
            code: ErrorCode::Unavailable,
            message: error.to_string(),
        })?;
        Ok(ToolOutput {
            text: format!("guardado na nota {id}\n"),
            ..ToolOutput::default()
        })
    }
}
