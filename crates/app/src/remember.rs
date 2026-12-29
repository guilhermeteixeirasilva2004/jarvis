use nexus_kernel::{Clock, Effect, ErrorCode, ToolError, ToolNameError};
use nexus_memory_core::{MemoryStore, NewNote, NoteText, Source};
use nexus_tools_core::{Authorized, RunLimits, Tool, ToolDefinition, ToolFailure, ToolOutput};
use serde::Deserialize;

/// Guarda uma nota do projeto atual ou, se for sobre o usuário, de todos. A
/// pergunta de permissão diz qual das duas.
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
    #[serde(default)]
    about: About,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum About {
    #[default]
    Project,
    User,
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
                description: "Save one short fact for future conversations: about=user for who the \
                              user is and what they prefer, in every project; about=project for \
                              this project. One fact per call, never a question or a request. \
                              Use only when the user asks you to remember something. \
                              Never save secrets."
                    .to_owned(),
                input_schema: r#"{"type":"object","properties":{"about":{"enum":["project","user"]},"text":{"type":"string"}},"required":["about","text"],"additionalProperties":false}"#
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
        let Arguments { text, about } = serde_json::from_str(arguments).map_err(invalid)?;
        let text = NoteText::parse(&text).map_err(invalid)?;
        Ok(vec![match about {
            About::Project => Effect::SaveNote(text.to_string()),
            About::User => Effect::SaveUserNote(text.to_string()),
        }])
    }

    fn run(&self, action: Authorized<'_>, _: RunLimits<'_>) -> Result<ToolOutput, ToolFailure> {
        // O texto gravado é o que foi mostrado e aprovado.
        let (project, text) = match action.effects() {
            [Effect::SaveNote(text)] => (Some(self.project.clone()), text),
            [Effect::SaveUserNote(text)] => (None, text),
            _ => return Err(invalid("expected one note").into()),
        };
        let note = NewNote {
            project,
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
