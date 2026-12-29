//! Registro de tudo que foi negado, autorizado e feito: `docs/DADOS.md`,
//! seção 3.

use std::fmt::Write;

use nexus_kernel::{ActionId, Effect, Risk, Timestamp, ToolName};
use serde::Serialize;
use sha2::{Digest, Sha256};

/// Hash anterior ao primeiro registro de todos.
pub const GENESIS_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

const MAX_PATH_CHARS: usize = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditEventKind {
    Denied,
    Authorized,
    Succeeded,
    Failed,
}

impl AuditEventKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Denied => "denied",
            Self::Authorized => "authorized",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecidedBy {
    Policy,
    User,
}

impl DecidedBy {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Policy => "policy",
            Self::User => "user",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEvent {
    pub at: Timestamp,
    pub action: ActionId,
    pub kind: AuditEventKind,
    pub tool: ToolName,
    pub risk: Risk,
    pub decided_by: DecidedBy,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("audit log failed: {0}")]
pub struct AuditError(pub String);

/// Só acrescenta. `Ok` quer dizer que o registro já está no disco.
pub trait AuditLog {
    fn append(&self, event: &AuditEvent) -> Result<(), AuditError>;
}

/// Um registro como fica salvo. A mesma conta serve para gravar e conferir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ChainEntry<'a> {
    pub seq: u64,
    pub at: &'a str,
    pub action_id: &'a str,
    pub event: &'a str,
    pub tool: &'a str,
    pub risk: &'a str,
    pub decided_by: &'a str,
    pub detail: &'a str,
    pub prev_hash: &'a str,
}

impl ChainEntry<'_> {
    /// SHA-256 do registro em JSON, com o hash do anterior incluído. O JSON
    /// separa os campos, então mover texto de um para outro muda o hash.
    pub fn hash(&self) -> Result<String, AuditError> {
        let json = serde_json::to_vec(self).map_err(|error| AuditError(error.to_string()))?;
        let mut hash = String::with_capacity(64);
        for byte in Sha256::digest(&json) {
            // Escrever em `String` não falha.
            let _ = write!(hash, "{byte:02x}");
        }
        Ok(hash)
    }
}

#[derive(Serialize)]
struct Detail<'a> {
    arguments_hash: &'a str,
    effects: Vec<EffectSummary<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum EffectSummary<'a> {
    Read(String),
    Write(String),
    Run {
        program: &'a str,
        args: usize,
    },
    ChangeTests,
    WithoutCopy,
    Call {
        server: &'a str,
        tool: &'a str,
    },
    /// Só o tamanho: o texto é conteúdo.
    Note(usize),
    UserNote(usize),
    Branch(&'a str),
    Commit {
        branch: &'a str,
        files: usize,
        tree: &'a str,
    },
    Init,
    Push {
        url: &'a str,
        branch: &'a str,
        head: &'a str,
    },
}

/// Caminhos e programas, mas não os argumentos nem o conteúdo, que podem ter
/// segredos. O hash liga o registro à ação completa, salva na sessão.
pub(crate) fn detail(arguments_hash: &str, effects: &[Effect]) -> String {
    let shorten = |path: &str| path.chars().take(MAX_PATH_CHARS).collect();
    let effects = effects
        .iter()
        .map(|effect| match effect {
            Effect::ReadPath(path) => EffectSummary::Read(shorten(path)),
            Effect::WritePath(path) => EffectSummary::Write(shorten(path)),
            Effect::ChangeTests => EffectSummary::ChangeTests,
            Effect::WithoutCopy => EffectSummary::WithoutCopy,
            Effect::CallServer { server, tool } => EffectSummary::Call { server, tool },
            Effect::SaveNote(text) => EffectSummary::Note(text.chars().count()),
            Effect::SaveUserNote(text) => EffectSummary::UserNote(text.chars().count()),
            Effect::GitBranch { name, .. } => EffectSummary::Branch(name),
            Effect::GitCommit(plan) => EffectSummary::Commit {
                branch: &plan.branch,
                files: plan.files.len(),
                tree: &plan.tree,
            },
            Effect::GitInit => EffectSummary::Init,
            Effect::GitPush(plan) => EffectSummary::Push {
                url: &plan.url,
                branch: &plan.branch,
                head: &plan.head,
            },
            Effect::RunProgram { program, args } => EffectSummary::Run {
                program,
                args: args.len(),
            },
        })
        .collect();
    let detail = Detail {
        arguments_hash,
        effects,
    };
    serde_json::to_string(&detail).unwrap_or_else(|_| "{}".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detail_has_paths_and_programs_but_not_arguments() {
        let effects = [
            Effect::ReadPath("a.rs".to_owned()),
            Effect::RunProgram {
                program: "python3".to_owned(),
                args: vec!["--senha".to_owned(), "abc123".to_owned()],
            },
        ];
        let note = [Effect::SaveNote("é isso".to_owned())];
        assert_eq!(
            detail("h", &note),
            r#"{"arguments_hash":"h","effects":[{"note":6}]}"#
        );
        assert_eq!(
            detail("h", &effects),
            r#"{"arguments_hash":"h","effects":[{"read":"a.rs"},{"run":{"program":"python3","args":2}}]}"#
        );
    }

    #[test]
    fn every_field_changes_the_hash() {
        let entry = ChainEntry {
            seq: 1,
            at: "t",
            action_id: "i",
            event: "e",
            tool: "f",
            risk: "R0",
            decided_by: "policy",
            detail: "{}",
            prev_hash: GENESIS_HASH,
        };
        let variants = [
            ChainEntry { seq: 2, ..entry },
            ChainEntry { at: "x", ..entry },
            ChainEntry {
                action_id: "x",
                ..entry
            },
            ChainEntry {
                event: "x",
                ..entry
            },
            ChainEntry { tool: "x", ..entry },
            ChainEntry { risk: "x", ..entry },
            ChainEntry {
                decided_by: "x",
                ..entry
            },
            ChainEntry {
                detail: "x",
                ..entry
            },
            ChainEntry {
                prev_hash: "x",
                ..entry
            },
        ];
        let original = entry.hash().unwrap();
        assert_eq!(original.len(), 64);
        for variant in variants {
            assert_ne!(variant.hash().unwrap(), original);
        }
    }
}
