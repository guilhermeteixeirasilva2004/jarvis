//! O git do projeto. Toda chamada roda no sandbox, sem rede e sem ganchos.

use std::path::{Path, PathBuf};

use nexus_kernel::{ErrorCode, ToolError};
use nexus_tools_core::{CommandBudget, RunLimits};

use super::GitTools;
use crate::Workspace;
use crate::protect::Protected;
use crate::sandbox::{End, GitAccess, Launch};
use crate::workspace::refuse;

const GIT: &str = "/usr/bin/git";
/// Vêm antes de qualquer configuração do projeto. Nada aqui pode executar outro
/// programa.
const OPTIONS: &[&str] = &[
    "--no-pager",
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.untrackedCache=false",
    "-c",
    "core.splitIndex=false",
    // Avisos se misturariam com a resposta.
    "-c",
    "core.safecrlf=false",
    "-c",
    "commit.gpgSign=false",
    "-c",
    "log.showSignature=false",
    "-c",
    "gc.auto=0",
    "-c",
    "maintenance.auto=false",
    "-c",
    "submodule.recurse=false",
    "-c",
    "color.ui=false",
];
const MEMORY_MB: u32 = 512;
/// Falha do próprio git não deve encher o contexto.
const MAX_REASON: usize = 400;

pub(super) struct Repository<'a> {
    pub(super) tools: &'a GitTools,
    pub(super) workspace: &'a Workspace,
    pub(super) protected: Protected,
    pub(super) limits: RunLimits<'a>,
}

pub(super) struct Output {
    pub(super) succeeded: bool,
    pub(super) bytes: Vec<u8>,
}

impl Repository<'_> {
    /// Como [`Self::run`], mas uma falha do git é um erro.
    pub(super) fn checked(
        &self,
        access: GitAccess<'_>,
        command: &[&str],
        files: &[String],
    ) -> Result<Vec<u8>, ToolError> {
        let output = self.run(access, command, files, &[])?;
        if output.succeeded {
            return Ok(output.bytes);
        }
        let reason = String::from_utf8_lossy(&output.bytes);
        let reason: String = reason.trim().chars().take(MAX_REASON).collect();
        Err(refuse(
            ErrorCode::CommandFailed,
            format!("git failed: {reason}"),
        ))
    }

    pub(super) fn run(
        &self,
        access: GitAccess<'_>,
        command: &[&str],
        files: &[String],
        extra: &[PathBuf],
    ) -> Result<Output, ToolError> {
        let mut args: Vec<String> = OPTIONS
            .iter()
            .chain(command)
            .map(|arg| (*arg).to_owned())
            .collect();
        if !files.is_empty() {
            args.push("--".to_owned());
            args.extend_from_slice(files);
        }
        let launch = Launch {
            root: Path::new(self.workspace.root()),
            protected: &self.protected,
            program: GIT,
            args: &args,
            downloads: false,
            read_only: true,
            extra,
            budget: CommandBudget {
                memory_mb: MEMORY_MB,
                jobs: 1,
            },
            git: Some(access),
        };
        let finished = self
            .tools
            .sandbox
            .run(launch, self.limits.time_left, self.limits.is_cancelled)
            .map_err(|error| {
                tracing::error!(%error, "sandbox failed");
                refuse(ErrorCode::Unavailable, "the sandbox failed")
            })?;
        let succeeded = match finished.end {
            // O git nunca usa estes dois: quem falhou foi o isolamento.
            End::Exited(Some(126 | 127)) => {
                tracing::error!("git was not confined");
                return Err(refuse(ErrorCode::Unavailable, "the sandbox failed"));
            }
            End::Exited(code) => code == Some(0),
            End::TimedOut => return Err(refuse(ErrorCode::Timeout, "git took too long")),
            End::Cancelled => return Err(refuse(ErrorCode::Unavailable, "cancelled")),
            End::TooMuchOutput => {
                return Err(refuse(
                    ErrorCode::TooLarge,
                    "too many changes to check at once; only the user can do this one",
                ));
            }
        };
        Ok(Output {
            succeeded,
            bytes: finished.output,
        })
    }
}
