use std::rc::Rc;

use jarvis_kernel::{Effect, ErrorCode, ToolError, ToolNameError};
use jarvis_tools_core::{Authorized, RunLimits, Tool, ToolDefinition, ToolFailure, ToolOutput};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::workspace::{declare, refuse};
use crate::write::{replaced, same_breaks};
use crate::{History, Seen, TestLock, Workspace};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileLimits {
    /// Texto devolvido ao modelo por ação.
    pub max_output_bytes: usize,
    /// Maior arquivo que se lê ou grava.
    pub max_file_bytes: u64,
    /// Arquivos e pastas visitados por listagem ou busca.
    pub max_entries: usize,
}

impl Default for FileLimits {
    fn default() -> Self {
        Self {
            max_output_bytes: 8_192,
            max_file_bytes: 2 * 1024 * 1024,
            max_entries: 20_000,
        }
    }
}

pub struct FileTools {
    pub workspace: Workspace,
    pub history: Rc<History>,
    pub limits: FileLimits,
    pub tests: TestLock,
    pub seen: Seen,
}

#[derive(Clone, Copy)]
enum Operation {
    List,
    Read,
    Search,
    Create,
    Edit,
}

const DEFINITIONS: [(Operation, &str, &str, &str); 5] = [
    (
        Operation::List,
        "list_files",
        "List the files inside a directory, recursively. Use \".\" for the whole project.",
        r#"{"type":"object","properties":{"path":{"type":"string"}},"required":["path"],"additionalProperties":false}"#,
    ),
    (
        Operation::Read,
        "read_file",
        "Read a text file. Large files are cut; continue with start_line.",
        r#"{"type":"object","properties":{"path":{"type":"string"},"start_line":{"type":"integer","minimum":1}},"required":["path"],"additionalProperties":false}"#,
    ),
    (
        Operation::Search,
        "search_text",
        "Find an exact text, not a regex, in a file or directory. Returns path:line: content.",
        r#"{"type":"object","properties":{"text":{"type":"string"},"path":{"type":"string"}},"required":["text","path"],"additionalProperties":false}"#,
    ),
    (
        Operation::Create,
        "write_file",
        "Create a new text file. If it already exists, replace it with the complete new content; this only works after read_file showed all of it.",
        r#"{"type":"object","properties":{"path":{"type":"string"},"content":{"type":"string"}},"required":["path","content"],"additionalProperties":false}"#,
    ),
    (
        Operation::Edit,
        "edit_file",
        "Replace an exact text snippet in an existing file. It must appear only once, unless all is true: then every occurrence changes, as in a rename. In an empty file, old is empty.",
        r#"{"type":"object","properties":{"path":{"type":"string"},"old":{"type":"string"},"new":{"type":"string"},"all":{"type":"boolean"}},"required":["path","old","new"],"additionalProperties":false}"#,
    ),
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListArguments {
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadArguments {
    path: String,
    #[serde(default = "first_line")]
    start_line: usize,
    /// Aceito, mas não oferecido: o modelo pedia sempre 10 linhas e decidia sem
    /// ver o resto. O corte por tamanho já basta.
    #[serde(default = "all_lines")]
    max_lines: usize,
}

const fn first_line() -> usize {
    1
}

const fn all_lines() -> usize {
    usize::MAX
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchArguments {
    text: String,
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateArguments {
    path: String,
    content: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EditArguments {
    path: String,
    pub(crate) old: String,
    pub(crate) new: String,
    #[serde(default)]
    pub(crate) all: bool,
}

fn parse<T: DeserializeOwned>(arguments: &str) -> Result<T, ToolError> {
    serde_json::from_str(arguments)
        .map_err(|error| refuse(ErrorCode::InvalidArguments, error.to_string()))
}

fn writes(path: String, changes_tests: bool) -> Vec<Effect> {
    let mut effects = vec![Effect::WritePath(path)];
    if changes_tests {
        effects.push(Effect::ChangeTests);
    }
    effects
}

struct FileTool<'a> {
    files: &'a FileTools,
    operation: Operation,
    definition: ToolDefinition,
}

impl FileTools {
    pub fn tools(&self) -> Result<Vec<Box<dyn Tool + '_>>, ToolNameError> {
        DEFINITIONS
            .iter()
            .map(|(operation, name, description, input_schema)| {
                Ok(Box::new(FileTool {
                    files: self,
                    operation: *operation,
                    definition: ToolDefinition {
                        name: name.parse()?,
                        description: (*description).to_owned(),
                        input_schema: (*input_schema).to_owned(),
                    },
                }) as Box<dyn Tool + '_>)
            })
            .collect()
    }
}

impl Tool for FileTool<'_> {
    fn definition(&self) -> &ToolDefinition {
        &self.definition
    }

    fn effects(&self, arguments: &str) -> Result<Vec<Effect>, ToolError> {
        let workspace = &self.files.workspace;
        let read = |path: &str| Ok(Effect::ReadPath(workspace.target(path)?));
        let effect = match self.operation {
            Operation::List => read(&parse::<ListArguments>(arguments)?.path),
            Operation::Read => {
                let wanted: ReadArguments = parse(arguments)?;
                if wanted.start_line == 0 || wanted.max_lines == 0 {
                    return Err(refuse(
                        ErrorCode::InvalidArguments,
                        "start_line and max_lines must be at least 1",
                    ));
                }
                read(&wanted.path)
            }
            Operation::Search => {
                let wanted: SearchArguments = parse(arguments)?;
                if wanted.text.trim().is_empty() {
                    return Err(refuse(
                        ErrorCode::InvalidArguments,
                        "text must not be empty",
                    ));
                }
                read(&wanted.path)
            }
            Operation::Create => {
                let wanted: CreateArguments = parse(arguments)?;
                if workspace.has_file(&wanted.path) {
                    let real = workspace.resolve(&wanted.path)?;
                    let path = workspace.target(&wanted.path)?;
                    self.files.check_seen(&real)?;
                    let changes_tests = self
                        .files
                        .changes_tests(&path, |current| Ok(same_breaks(current, &wanted.content)));
                    return Ok(writes(path, changes_tests));
                }
                let path = workspace.resolve_new(&wanted.path)?;
                Ok(Effect::WritePath(declare(path)))
            }
            Operation::Edit => {
                let wanted: EditArguments = parse(arguments)?;
                let path = workspace.target(&wanted.path)?;
                let changes_tests = self
                    .files
                    .changes_tests(&path, |current| Ok(replaced(&path, current, &wanted)?.0));
                return Ok(writes(path, changes_tests));
            }
        }?;
        Ok(vec![effect])
    }

    fn run(
        &self,
        action: Authorized<'_>,
        limits: RunLimits<'_>,
    ) -> Result<ToolOutput, ToolFailure> {
        let files = self.files;
        let arguments = action.arguments();
        if let Operation::Create = self.operation {
            let CreateArguments { path, content } = parse(arguments)?;
            if files.workspace.has_file(&path) {
                let path = files.workspace.authorized(&action)?;
                let accepted = action.effects().contains(&Effect::ChangeTests);
                return Ok(files.overwrite(action.id(), &path, &content, accepted)?);
            }
            let path = files.workspace.authorized_new(&action)?;
            return Ok(files.create(action.id(), &path, &content)?);
        }
        let path = files.workspace.authorized(&action)?;
        let output = match self.operation {
            Operation::List | Operation::Create => files.list(&path, limits),
            Operation::Read => {
                let wanted: ReadArguments = parse(arguments)?;
                files.read(&path, wanted.start_line, wanted.max_lines)
            }
            Operation::Search => {
                let wanted: SearchArguments = parse(arguments)?;
                files.search(&path, wanted.text.trim_end_matches('\n'), limits)
            }
            Operation::Edit => {
                let wanted: EditArguments = parse(arguments)?;
                let accepted = action.effects().contains(&Effect::ChangeTests);
                files.edit(action.id(), &path, &wanted, accepted)
            }
        }?;
        Ok(output)
    }
}
