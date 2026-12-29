//! Começar o git, criar branch, fazer commit e enviar para o GitHub. Apagar e
//! reescrever histórico não existem aqui: `PROJETO.md`, ADRs 061 e 062.

mod init;
mod parse;
mod push;
mod repository;
mod runner;

use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use nexus_kernel::{Effect, ErrorCode, ToolError, ToolNameError};
use nexus_tools_core::{Authorized, RunLimits, Tool, ToolDefinition, ToolFailure, ToolOutput};
use serde::Deserialize;

use crate::workspace::refuse;
use crate::{Sandbox, Workspace};
use init::Init;
use push::Push;
use runner::Repository;

const MAX_MESSAGE: usize = 2_000;
const MAX_BRANCH: usize = 80;
/// Preparar acontece antes da pergunta, sem o prazo da ação.
const PREPARE: RunLimits<'static> = RunLimits {
    is_cancelled: &|| false,
    time_left: Duration::from_secs(20),
};

pub const GITHUB: &str = "https://github.com";

pub struct GitTools {
    pub sandbox: Rc<Sandbox>,
    /// Pasta pessoal, onde o git guarda o nome e o e-mail do usuário.
    pub home: PathBuf,
    /// Esta linha tem uma chave ou senha?
    pub holds_key: fn(&str) -> bool,
    /// Onde o usuário guarda a chave do GitHub que criou para o Nexus.
    pub token: PathBuf,
    /// O único lugar para onde se envia: [`GITHUB`], menos nos testes.
    pub server: String,
}

impl GitTools {
    pub fn tools<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> Result<Vec<Box<dyn Tool + 'a>>, ToolNameError> {
        Ok(vec![
            Box::new(CreateBranch {
                git: self,
                workspace,
                definition: definition(
                    "git_branch",
                    "Create a git branch from where the project is and switch to it. \
                                  Use only when the user asks for a branch or a commit.",
                    r#"{"type":"object","properties":{"name":{"type":"string"}},"required":["name"],"additionalProperties":false}"#,
                )?,
            }),
            Box::new(Commit {
                git: self,
                workspace,
                definition: definition(
                    "git_commit",
                    "Commit changed files to the current branch, never to main, except the first one. The \
                                  user sees every change first. paths are files or directories; \
                                  \".\" is everything. Use only when the user asks for a commit.",
                    r#"{"type":"object","properties":{"message":{"type":"string"},"paths":{"type":"array","items":{"type":"string"}}},"required":["message","paths"],"additionalProperties":false}"#,
                )?,
            }),
            Box::new(Init {
                git: self,
                workspace,
                definition: definition(
                    "git_init",
                    "Start using git in this project, which does not have it yet. Use when the \
                     user asks for a commit, a branch or GitHub.",
                    NOTHING,
                )?,
            }),
            Box::new(Push {
                git: self,
                workspace,
                definition: definition(
                    "git_push",
                    "Send the commits of the current branch to GitHub, never main. The user sees \
                     what goes first. Use only when the user asks to push or send.",
                    NOTHING,
                )?,
            }),
        ])
    }

    fn repository<'a>(
        &'a self,
        workspace: &'a Workspace,
        limits: RunLimits<'a>,
    ) -> Result<Repository<'a>, ToolError> {
        if !repository::is_plain(workspace) {
            return Err(refuse(
                ErrorCode::Unavailable,
                "this project has no git repository of its own",
            ));
        }
        Ok(Repository {
            tools: self,
            workspace,
            protected: workspace.protected()?,
            limits,
        })
    }
}

/// Sem `.` nem `..`, para comparar com o que o git escreve.
fn only_text(path: &Path) -> Result<PathBuf, ToolError> {
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(refuse(
                    ErrorCode::OutsideWorkspace,
                    "use a path relative to the workspace, without ..",
                ));
            }
            part => clean.push(part),
        }
    }
    if clean.to_str().is_none() {
        return Err(refuse(
            ErrorCode::InvalidArguments,
            "the file name is not valid UTF-8",
        ));
    }
    Ok(clean)
}

/// Uma ferramenta sem argumentos.
const NOTHING: &str = r#"{"type":"object","properties":{},"additionalProperties":false}"#;

fn definition(name: &str, text: &str, schema: &str) -> Result<ToolDefinition, ToolNameError> {
    Ok(ToolDefinition {
        name: name.parse()?,
        description: text.to_owned(),
        input_schema: schema.to_owned(),
    })
}

/// O que dizer a quem pede um comando do git que muda algo. Sem o próximo passo, o
/// modelo repetia o mesmo comando até a tarefa parar.
pub(crate) fn instead_of_command(workspace: &Workspace) -> &'static str {
    if repository::is_missing(workspace) {
        "this project does not use git yet, and run_command cannot start it; call git_init"
    } else {
        "run_command only reads git; call git_branch, git_commit or git_push instead. Nothing else \
         can be done here: for anything else, tell the user which git command to run"
    }
}

fn parsed<'a, T: Deserialize<'a>>(arguments: &'a str) -> Result<T, ToolError> {
    serde_json::from_str(arguments)
        .map_err(|error| refuse(ErrorCode::InvalidArguments, error.to_string()))
}

fn unexpected() -> ToolFailure {
    refuse(ErrorCode::Internal, "unexpected effects").into()
}

struct CreateBranch<'a> {
    git: &'a GitTools,
    workspace: &'a Workspace,
    definition: ToolDefinition,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BranchArguments {
    name: String,
}

/// Mais curto do que o git aceita: nada que um terminal ou um endereço leia de
/// outro jeito.
fn is_simple_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_BRANCH
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
}

impl Tool for CreateBranch<'_> {
    fn definition(&self) -> &ToolDefinition {
        &self.definition
    }

    fn is_available(&self) -> bool {
        repository::is_plain(self.workspace)
    }

    fn effects(&self, arguments: &str) -> Result<Vec<Effect>, ToolError> {
        let BranchArguments { name } = parsed(arguments)?;
        let repository = self.git.repository(self.workspace, PREPARE)?;
        if !is_simple_name(&name) || name == "HEAD" || !repository.accepts_name(&name)? {
            return Err(refuse(
                ErrorCode::InvalidArguments,
                "not a branch name; use something like feat/short-name, without spaces or accents",
            ));
        }
        if repository.is_main(&name) || repository.has_branch(&name)? {
            return Err(refuse(
                ErrorCode::InvalidArguments,
                "this branch already exists; choose another name",
            ));
        }
        let from = repository.status()?.branch;
        Ok(vec![Effect::GitBranch {
            name,
            from: from.unwrap_or_else(|| "commit atual".to_owned()),
        }])
    }

    fn run(
        &self,
        action: Authorized<'_>,
        limits: RunLimits<'_>,
    ) -> Result<ToolOutput, ToolFailure> {
        let [Effect::GitBranch { name, .. }] = action.effects() else {
            return Err(unexpected());
        };
        self.git
            .repository(self.workspace, limits)?
            .create_branch(name)?;
        Ok(ToolOutput {
            text: format!("now on the new branch {name}\n"),
            ..ToolOutput::default()
        })
    }
}

struct Commit<'a> {
    git: &'a GitTools,
    workspace: &'a Workspace,
    definition: ToolDefinition,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommitArguments {
    message: String,
    paths: Vec<String>,
}

fn message(text: &str) -> Result<&str, ToolError> {
    let text = text.trim();
    let strange = |c: char| c.is_control() && c != '\n';
    if text.is_empty() || text.len() > MAX_MESSAGE || text.contains(strange) {
        return Err(refuse(
            ErrorCode::InvalidArguments,
            format!("the message must be plain text with 1 to {MAX_MESSAGE} bytes"),
        ));
    }
    Ok(text)
}

impl Tool for Commit<'_> {
    fn definition(&self) -> &ToolDefinition {
        &self.definition
    }

    fn is_available(&self) -> bool {
        repository::is_plain(self.workspace)
    }

    fn effects(&self, arguments: &str) -> Result<Vec<Effect>, ToolError> {
        let arguments: CommitArguments = parsed(arguments)?;
        let message = message(&arguments.message)?;
        if arguments.paths.is_empty() {
            return Err(refuse(
                ErrorCode::InvalidArguments,
                "paths is empty; use \".\" for everything that changed",
            ));
        }
        if message.lines().any(self.git.holds_key) {
            return Err(refuse(
                ErrorCode::DeniedByPolicy,
                "the message has something that looks like a key or password",
            ));
        }
        let plan = self
            .git
            .repository(self.workspace, PREPARE)?
            .plan(message, &arguments.paths)?;
        Ok(vec![Effect::GitCommit(Box::new(plan))])
    }

    fn run(
        &self,
        action: Authorized<'_>,
        limits: RunLimits<'_>,
    ) -> Result<ToolOutput, ToolFailure> {
        let [Effect::GitCommit(plan)] = action.effects() else {
            return Err(unexpected());
        };
        let id = self.git.repository(self.workspace, limits)?.commit(plan)?;
        let mut text = format!(
            "commit {id} on branch {}, {} files; nothing was sent anywhere\n",
            plan.branch,
            plan.files.len()
        );
        if !plan.left_out.is_empty() {
            text.push_str(&format!(
                "{} files that look like secrets were left out\n",
                plan.left_out.len()
            ));
        }
        Ok(ToolOutput {
            text,
            ..ToolOutput::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_messages_are_plain() {
        for good in ["feat/x", "fix-1", "a.b_c"] {
            assert!(is_simple_name(good), "{good}");
        }
        for bad in [
            "",
            "-x",
            "a b",
            "a\nb",
            "ação",
            "a@{1}",
            "a:b",
            &"x".repeat(81),
        ] {
            assert!(!is_simple_name(bad), "{bad}");
        }
        assert_eq!(message(" feat: x\n\ny ").unwrap(), "feat: x\n\ny");
        for bad in ["", " \n", "a\u{1b}b", &"x".repeat(2_001)] {
            assert!(message(bad).is_err());
        }
    }

    #[test]
    fn paths_stay_inside() {
        assert_eq!(only_text(Path::new("./a/./b/")).unwrap(), Path::new("a/b"));
        assert_eq!(only_text(Path::new(".")).unwrap(), Path::new(""));
        assert!(only_text(Path::new("a/../../b")).is_err());
    }
}
