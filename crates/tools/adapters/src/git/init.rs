use nexus_kernel::{Effect, ErrorCode, ToolError};
use nexus_tools_core::{Authorized, RunLimits, Tool, ToolDefinition, ToolFailure, ToolOutput};
use serde::Deserialize;

use super::runner::Repository;
use super::{GitTools, parsed, repository, unexpected};
use crate::Workspace;
use crate::sandbox::GitAccess;
use crate::workspace::{io_error, refuse};

/// Só aparece em um projeto sem git.
pub(super) struct Init<'a> {
    pub(super) git: &'a GitTools,
    pub(super) workspace: &'a Workspace,
    pub(super) definition: ToolDefinition,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {}

impl Init<'_> {
    fn check(&self) -> Result<(), ToolError> {
        if repository::is_missing(self.workspace) {
            return Ok(());
        }
        Err(refuse(
            ErrorCode::Unavailable,
            "this project, or a folder above it, already uses git",
        ))
    }
}

impl Tool for Init<'_> {
    fn definition(&self) -> &ToolDefinition {
        &self.definition
    }

    fn is_available(&self) -> bool {
        repository::is_missing(self.workspace)
    }

    fn effects(&self, arguments: &str) -> Result<Vec<Effect>, ToolError> {
        let Arguments {} = parsed(arguments)?;
        self.check()?;
        Ok(vec![Effect::GitInit])
    }

    fn run(
        &self,
        action: Authorized<'_>,
        limits: RunLimits<'_>,
    ) -> Result<ToolOutput, ToolFailure> {
        let [Effect::GitInit] = action.effects() else {
            return Err(unexpected());
        };
        self.check()?;
        // Fora do sandbox só se cria a pasta vazia: lá dentro o projeto é só leitura.
        let dir = &self.workspace.dir;
        dir.create_dir(".git").map_err(|error| io_error(&error))?;
        // Sem modelo, para não trazer ganchos.
        let command = ["init", "--quiet", "--initial-branch=main", "--template="];
        let made = self.workspace.protected().and_then(|protected| {
            Repository {
                tools: self.git,
                workspace: self.workspace,
                protected,
                limits,
            }
            .checked(GitAccess::Write, &command, &[])
        });
        if let Err(error) = made {
            // A pasta é a que acabou de ser criada aqui.
            if let Err(error) = dir.remove_dir_all(".git") {
                tracing::warn!(%error, "an unfinished repository was left");
            }
            return Err(error.into());
        }
        Ok(ToolOutput {
            text: "this project now uses git, on branch main, with no commit yet; git_commit \
                   makes the first one\n"
                .to_owned(),
            ..ToolOutput::default()
        })
    }
}
