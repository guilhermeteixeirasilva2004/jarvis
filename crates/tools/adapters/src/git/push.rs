//! Envia um branch para o GitHub: `PROJETO.md`, ADR 062. O git que fala com a
//! internet parte de um repositório vazio e só recebe um endereço já conferido.

use std::collections::BTreeSet;
use std::fmt;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use nexus_kernel::{Effect, ErrorCode, PushPlan, ToolError};
use nexus_tools_core::{Authorized, RunLimits, Tool, ToolDefinition, ToolFailure, ToolOutput};
use serde::Deserialize;

use super::repository::{Staging, unexpected as odd_answer};
use super::runner::Repository;
use super::{GitTools, PREPARE, parsed, repository, unexpected};
use crate::Workspace;
use crate::sandbox::GitAccess;
use crate::workspace::refuse;

const CREATE_ON_GITHUB: &str = "Do not try again: tell the user to run, in the project folder, gh \
    repo create NAME --private --source=. --push, which creates the repository on GitHub and sends \
    main; later branches can go with git_push";
/// Uma chave do GitHub tem bem menos.
const MAX_TOKEN: u64 = 512;

/// A chave do GitHub. Não aparece em log, erro nem mensagem.
struct SecretString(String);

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString(…)")
    }
}

impl SecretString {
    /// Recusa um arquivo que outra pessoa poderia ler ou trocar.
    fn read(path: &Path, home: &Path) -> Option<Self> {
        let metadata = fs::symlink_metadata(path).ok()?;
        let owner = fs::metadata(home).ok()?.uid();
        if !metadata.is_file()
            || metadata.permissions().mode() & 0o077 != 0
            || metadata.uid() != owner
        {
            tracing::error!("the token file is open to others, or is not a plain file");
            return None;
        }
        let mut text = String::new();
        File::open(path)
            .ok()?
            .take(MAX_TOKEN)
            .read_to_string(&mut text)
            .ok()?;
        let token = text.trim();
        // Outro caractere mudaria o endereço em que a chave é escrita.
        let is_plain = token.len() >= 20
            && token
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
        is_plain.then(|| Self(token.to_owned()))
    }

    /// Uma linha no formato do `git credential-store`.
    fn for_server(&self, server: &str) -> Option<Vec<u8>> {
        let (protocol, host) = server.split_once("://")?;
        Some(format!("{protocol}://x-access-token:{}@{host}\n", self.0).into_bytes())
    }
}

/// O endereço no formato do servidor, ou `None` se leva a outro lugar.
fn address(server: &str, origin: &str) -> Option<String> {
    let host = server.split_once("://")?.1;
    let path = [
        format!("{server}/"),
        format!("git@{host}:"),
        format!("ssh://git@{host}/"),
    ]
    .iter()
    .find_map(|start| origin.strip_prefix(start.as_str()))?;
    let path = path.strip_suffix('/').unwrap_or(path);
    let (owner, name) = path.strip_suffix(".git").unwrap_or(path).split_once('/')?;
    let is_simple = |part: &str| {
        !part.is_empty()
            && !part.starts_with(['.', '-'])
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    };
    (is_simple(owner) && is_simple(name)).then(|| format!("{server}/{owner}/{name}"))
}

fn blocked(message: impl Into<String>) -> ToolError {
    refuse(ErrorCode::Unavailable, message)
}

impl Repository<'_> {
    fn token(&self) -> Result<SecretString, ToolError> {
        SecretString::read(&self.tools.token, &self.tools.home).ok_or_else(|| {
            blocked(
                "Nexus has no GitHub key. Do not try again: tell the user that git_push needs a \
                 fine-grained token in ~/.config/nexus/github-token, as the README explains, and \
                 that they can also run git push themselves",
            )
        })
    }

    fn plan_push(&self) -> Result<PushPlan, ToolError> {
        let origins = self.settings()?.origins;
        let [origin] = &origins[..] else {
            return Err(blocked(if origins.is_empty() {
                format!("this project is not on GitHub yet. {CREATE_ON_GITHUB}")
            } else {
                "origin has more than one address, so only the user can push here".to_owned()
            }));
        };
        let url = address(&self.tools.server, origin).ok_or_else(|| {
            blocked("origin is not a GitHub repository, so only the user can push here")
        })?;
        let status = self.status()?;
        let (Some(branch), Some(head)) = (status.branch, status.base) else {
            return Err(blocked("there is no branch with a commit to push"));
        };
        if self.is_main(&branch) {
            return Err(refuse(
                ErrorCode::InvalidArguments,
                format!(
                    "{branch} is never sent from here; create a branch with git_branch, commit \
                     there and push it, or tell the user to push {branch}"
                ),
            ));
        }
        let sent = format!("refs/remotes/origin/{branch}");
        let known = self.run(
            GitAccess::Read,
            &["rev-parse", "--verify", "--quiet", &sent],
            &[],
            &[],
        )?;
        if known.succeeded && known.bytes.trim_ascii() == head.as_bytes() {
            return Err(refuse(
                ErrorCode::InvalidArguments,
                "everything committed on this branch was already sent",
            ));
        }
        self.token()?;
        self.refuse_leaks(&head)?;
        let commits = self.log(&head, &["--format=%h %s"])?;
        let authors: BTreeSet<String> = self
            .log(&head, &["--format=%an <%ae>"])?
            .into_iter()
            .collect();
        Ok(PushPlan {
            url,
            branch,
            head,
            commits,
            authors: authors.into_iter().collect(),
        })
    }

    /// Só o que o servidor ainda não tem, até onde este computador sabe.
    fn log(&self, head: &str, format: &[&str]) -> Result<Vec<String>, ToolError> {
        let bytes = self.checked(
            GitAccess::Read,
            &[&["log"], format, &[head, "--not", "--remotes=origin"]].concat(),
            &[],
        )?;
        Ok(String::from_utf8_lossy(&bytes)
            .lines()
            .map(str::to_owned)
            .collect())
    }

    /// Um segredo que já estava em um commit, talvez feito à mão. Depois de
    /// enviado, não tem volta.
    fn refuse_leaks(&self, head: &str) -> Result<(), ToolError> {
        let names = self.log(
            head,
            &["--format=", "--name-only", "--diff-filter=ACMRT", "-c"],
        )?;
        let lines = self.log(
            head,
            &[
                "--format=%B",
                "-p",
                "-c",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
            ],
        )?;
        let is_new = |line: &&String| !line.starts_with(['-', ' ']) || line.starts_with(" +");
        if names.iter().any(|name| self.is_secret(name))
            || lines
                .iter()
                .filter(is_new)
                .any(|line| (self.tools.holds_key)(line))
        {
            return Err(refuse(
                ErrorCode::DeniedByPolicy,
                "a commit on this branch has a secret file or something that looks like a key, so \
                 nothing was sent; tell the user, because only they can take it out of the history",
            ));
        }
        Ok(())
    }

    fn push(&self, approved: &PushPlan) -> Result<(), ToolError> {
        if self.plan_push().as_ref() != Ok(approved) {
            return Err(blocked(
                "the branch changed while the user was deciding; nothing was sent, try again",
            ));
        }
        let token = self.token()?;
        let server = &self.tools.server;
        let credentials = token.for_server(server).ok_or_else(odd_answer)?;
        let cache = &self.tools.sandbox.settings().cache;
        let stage = Staging::open(cache)
            .and_then(|stage| {
                fs::create_dir(stage.path().join("refs"))?;
                fs::write(stage.path().join("HEAD"), "ref: refs/heads/none\n")?;
                Ok(stage)
            })
            .map_err(|error| {
                tracing::error!(%error, "no staging area");
                blocked("the push could not be prepared")
            })?;
        let access = GitAccess::Push {
            stage: stage.path(),
            credentials: &credentials,
            protocol: server.split_once("://").map_or("https", |(name, _)| name),
        };
        // Sem `+` na referência, o git nunca apaga o que já está lá.
        let reference = format!("{}:refs/heads/{}", approved.head, approved.branch);
        let output = self.run(
            access,
            &[
                "-c",
                "credential.helper=store --file=/credentials",
                "push",
                "--porcelain",
                "--no-verify",
                "--no-follow-tags",
                "--recurse-submodules=no",
                &approved.url,
                &reference,
            ],
            &[],
            &[],
        )?;
        if !output.succeeded {
            // O texto é do servidor: fica no log, sem a chave, e o modelo recebe a causa.
            let text = String::from_utf8_lossy(&output.bytes).replace(&token.0, "…");
            tracing::error!(reason = %text.chars().take(400).collect::<String>(), "push failed");
            return Err(blocked(reason(&text)));
        }
        let sent = format!("refs/remotes/origin/{}", approved.branch);
        let command = ["update-ref", &sent, &approved.head];
        if let Err(error) = self.checked(GitAccess::Write, &command, &[]) {
            // Já foi enviado; só a próxima lista de commits sairá maior.
            tracing::warn!(reason = %error.message, "the sent branch was not recorded");
        }
        Ok(())
    }
}

fn reason(text: &str) -> &'static str {
    if text.contains("[rejected]") {
        "GitHub has commits on this branch that are not here; only the user can join them"
    } else if text.contains("Could not resolve host") || text.contains("Failed to connect") {
        "there is no internet connection; nothing was sent"
    } else if ["403", "401", "Authentication failed", "not found"]
        .iter()
        .any(|sign| text.contains(sign))
    {
        "GitHub refused the key; nothing was sent. Tell the user to check if the token expired and \
         if it can write to this repository"
    } else {
        "GitHub did not accept the push; nothing was sent, and the reason is in the Nexus log"
    }
}

pub(super) struct Push<'a> {
    pub(super) git: &'a GitTools,
    pub(super) workspace: &'a Workspace,
    pub(super) definition: ToolDefinition,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {}

impl Tool for Push<'_> {
    fn definition(&self) -> &ToolDefinition {
        &self.definition
    }

    fn is_available(&self) -> bool {
        repository::is_plain(self.workspace)
    }

    fn effects(&self, arguments: &str) -> Result<Vec<Effect>, ToolError> {
        let Arguments {} = parsed(arguments)?;
        let plan = self.git.repository(self.workspace, PREPARE)?.plan_push()?;
        Ok(vec![Effect::GitPush(Box::new(plan))])
    }

    fn run(
        &self,
        action: Authorized<'_>,
        limits: RunLimits<'_>,
    ) -> Result<ToolOutput, ToolFailure> {
        let [Effect::GitPush(plan)] = action.effects() else {
            return Err(unexpected());
        };
        self.git.repository(self.workspace, limits)?.push(plan)?;
        Ok(ToolOutput {
            text: format!("branch {} sent to {}\n", plan.branch, plan.url),
            ..ToolOutput::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_github_address_is_accepted() {
        let server = "https://github.com";
        for good in [
            "https://github.com/ana/loja",
            "https://github.com/ana/loja.git",
            "https://github.com/ana/loja/",
            "git@github.com:ana/loja.git",
            "ssh://git@github.com/ana/loja.git",
        ] {
            let expected = Some("https://github.com/ana/loja".to_owned());
            assert_eq!(address(server, good), expected, "{good}");
        }
        for bad in [
            "",
            "http://github.com/ana/loja",
            "https://github.com.outro.com/ana/loja",
            "https://x@github.com/ana/loja",
            "https://github.com@outro.com/ana/loja",
            "https://github.com/ana",
            "https://github.com/ana/loja/mais",
            "https://github.com/../loja",
            "https://github.com/ana/loja?x",
            "https://github.com/ana/lo ja",
            "ext::sh -c x",
            "/tmp/loja",
            "git@outro.com:ana/loja",
        ] {
            assert_eq!(address(server, bad), None, "{bad}");
        }
    }

    #[test]
    fn the_token_is_never_printed() {
        let token = SecretString("abc".to_owned());
        assert_eq!(format!("{token:?}"), "SecretString(…)");
        assert_eq!(
            token.for_server("https://github.com").unwrap(),
            b"https://x-access-token:abc@github.com\n"
        );
    }
}
