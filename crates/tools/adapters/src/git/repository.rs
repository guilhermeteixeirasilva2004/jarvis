//! Monta um commit fora do projeto, para ser mostrado, e grava o que foi aprovado.

use std::ffi::OsStr;
use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use nexus_kernel::{CommitPlan, ErrorCode, ToolError, is_main_branch};

use super::only_text;
use super::parse::{self, Settings, Status};
use super::runner::Repository;
use crate::Workspace;
use crate::protect::opened;
use crate::sandbox::GitAccess;
use crate::workspace::refuse;

const DIFF: &[&str] = &[
    "diff",
    "--cached",
    "--no-ext-diff",
    "--no-textconv",
    "--no-renames",
    "--submodule=short",
];
/// Um commit maior não dá para conferir em uma pergunta.
const MAX_FILES: usize = 300;
/// O GitHub avisa a partir de 50 MB.
const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;

/// Uma operação do git em andamento. Um commit agora a terminaria pela metade.
const UNFINISHED: &[&str] = &[
    "MERGE_HEAD",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "rebase-merge",
    "rebase-apply",
];

/// Onde o commit é montado. Some junto com a variável.
pub(super) struct Staging(PathBuf);

impl Staging {
    pub(super) fn open(cache: &Path) -> io::Result<Self> {
        // Uma tarefa por vez, então o nome pode ser fixo; uma queda deixa restos.
        let path = cache.join("git-stage");
        match fs::remove_dir_all(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path.join("objects"))?;
        Ok(Self(path))
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            tracing::warn!(%error, "the staging area was not deleted");
        }
    }
}

pub(super) fn unexpected() -> ToolError {
    refuse(
        ErrorCode::Unavailable,
        "git answered something unexpected; nothing was done",
    )
}

fn invalid(message: impl Into<String>) -> ToolError {
    refuse(ErrorCode::InvalidArguments, message)
}

impl Repository<'_> {
    pub(super) fn status(&self) -> Result<Status, ToolError> {
        let git = Path::new(".git");
        if UNFINISHED
            .iter()
            .any(|name| self.workspace.dir.symlink_metadata(git.join(name)).is_ok())
        {
            return Err(refuse(
                ErrorCode::Unavailable,
                "a merge or rebase is not finished; only the user can finish it",
            ));
        }
        let bytes = self.checked(
            GitAccess::Read,
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--branch",
                "--untracked-files=all",
                "--ignore-submodules=all",
                "--no-renames",
                "--no-ahead-behind",
            ],
            &[],
        )?;
        parse::status(&bytes).ok_or_else(unexpected)
    }

    /// Existe um branch com este nome?
    pub(super) fn has_branch(&self, name: &str) -> Result<bool, ToolError> {
        let reference = format!("refs/heads/{name}");
        let command = ["show-ref", "--verify", "--quiet", &reference];
        Ok(self.run(GitAccess::Read, &command, &[], &[])?.succeeded)
    }

    pub(super) fn accepts_name(&self, name: &str) -> Result<bool, ToolError> {
        let command = ["check-ref-format", "--branch", name];
        Ok(self.run(GitAccess::Read, &command, &[], &[])?.succeeded)
    }

    pub(super) fn create_branch(&self, name: &str) -> Result<(), ToolError> {
        let command = ["switch", "--quiet", "--no-track", "-c", name];
        self.checked(GitAccess::Write, &command, &[]).map(|_| ())
    }

    /// O principal pode ter outro nome no servidor.
    pub(super) fn is_main(&self, branch: &str) -> bool {
        let remote = self
            .workspace
            .read_text(".git/refs/remotes/origin/HEAD", 1_024)
            .unwrap_or_default();
        is_main_branch(branch)
            || remote.trim_end().strip_prefix("ref: refs/remotes/origin/") == Some(branch)
    }

    /// Monta o commit fora do projeto e diz o que ele teria.
    pub(super) fn plan(&self, message: &str, wanted: &[String]) -> Result<CommitPlan, ToolError> {
        let status = self.status()?;
        let branch = self.commit_branch(&status)?;
        let (name, email) = self.author()?;
        let (files, left_out) = self.choose(&status, wanted)?;
        self.refuse_filters(&files)?;

        let cache = &self.tools.sandbox.settings().cache;
        let staging = Staging::open(cache).map_err(|error| {
            tracing::error!(%error, "no staging area");
            refuse(ErrorCode::Unavailable, "the commit could not be prepared")
        })?;
        let stage = GitAccess::Stage(&staging.0);
        if let Some(base) = &status.base {
            self.checked(stage, &["read-tree", base], &[])?;
        }
        self.checked(stage, &["add", "-A"], &files)?;
        let tree = self.checked(stage, &["write-tree"], &[])?;
        let tree = parse::id(&tree).ok_or_else(unexpected)?;
        let names = self.checked(stage, &[DIFF, &["--name-only", "-z"]].concat(), &[])?;
        let diff = self.checked(stage, DIFF, &[])?;
        let patches = parse::patches(&names, &diff).ok_or_else(unexpected)?;
        if patches.is_empty() {
            return Err(invalid(
                "nothing changed in these paths since the last commit",
            ));
        }
        if let Some(patch) = patches
            .iter()
            .find(|patch| patch.added().any(self.tools.holds_key))
        {
            return Err(refuse(
                ErrorCode::DeniedByPolicy,
                format!(
                    "{} has something that looks like a key or password; take it out first",
                    patch.path
                ),
            ));
        }
        Ok(CommitPlan {
            branch,
            first: status.base.is_none(),
            author: format!("{name} <{email}>"),
            message: message.to_owned(),
            files: parse::changes(&patches),
            left_out,
            tree,
        })
    }

    /// Grava o que foi aprovado e devolve o hash curto.
    pub(super) fn commit(&self, approved: &CommitPlan) -> Result<String, ToolError> {
        let files: Vec<String> = approved
            .files
            .iter()
            .map(|change| change.path.clone())
            .collect();
        // Tudo de novo: os arquivos podem ter mudado durante a pergunta.
        // Com `./`, um nome que começa com `~` não é a pasta pessoal.
        let wanted: Vec<String> = files.iter().map(|file| format!("./{file}")).collect();
        if self.plan(&approved.message, &wanted).as_ref().ok()
            != Some(&CommitPlan {
                left_out: Vec::new(),
                ..approved.clone()
            })
        {
            return Err(refuse(
                ErrorCode::Unavailable,
                "the files changed while the user was deciding; nothing was committed, try again",
            ));
        }
        let (name, email) = self.author()?;
        self.checked(GitAccess::Write, &["add", "-A"], &files)?;
        let author = [
            "-c",
            &format!("user.name={name}"),
            "-c",
            &format!("user.email={email}"),
        ];
        let message = format!("--message={}", approved.message);
        let command = [
            "commit",
            "--quiet",
            "--no-verify",
            "--cleanup=whitespace",
            // Só estes: o que o usuário já tinha separado continua separado.
            "--only",
            &message,
        ];
        self.checked(GitAccess::Write, &[&author[..], &command].concat(), &files)?;
        let tree = self.checked(GitAccess::Read, &["rev-parse", "HEAD^{tree}"], &[])?;
        if parse::id(&tree).as_ref() != Some(&approved.tree) {
            tracing::error!("the commit is not the approved one");
            return Err(refuse(
                ErrorCode::Unavailable,
                "a commit was made, but it is not what the user approved; tell the user to check it",
            ));
        }
        let id = self.checked(GitAccess::Read, &["rev-parse", "--short", "HEAD"], &[])?;
        Ok(String::from_utf8_lossy(&id).trim().to_owned())
    }

    fn commit_branch(&self, status: &Status) -> Result<String, ToolError> {
        if status.conflicts {
            return Err(refuse(
                ErrorCode::Unavailable,
                "some files have conflicts; only the user can solve them",
            ));
        }
        match &status.branch {
            // Uma `main` vazia não tem nada pronto para proteger.
            Some(branch) if self.is_main(branch) && status.base.is_some() => Err(invalid(format!(
                "commits never go straight to {branch}; create a branch with git_branch first"
            ))),
            Some(branch) => Ok(branch.clone()),
            None => Err(invalid(
                "the project is not on a branch; create one with git_branch first",
            )),
        }
    }

    /// Quais arquivos mudados estão nos caminhos pedidos, e quais deles ficam de
    /// fora por parecerem segredo.
    fn choose(
        &self,
        status: &Status,
        wanted: &[String],
    ) -> Result<(Vec<String>, Vec<String>), ToolError> {
        let mut chosen = vec![false; status.changed.len()];
        for path in wanted {
            let path = only_text(self.workspace.relative(path)?)?;
            let mut any = false;
            for (file, chosen) in status.changed.iter().zip(&mut chosen) {
                if Path::new(file).starts_with(&path) {
                    *chosen = true;
                    any = true;
                }
            }
            if !any {
                return Err(invalid(format!(
                    "nothing changed in {}; git status shows what changed",
                    opened(&path).display()
                )));
            }
        }
        let chosen = status.changed.iter().zip(chosen);
        let (left_out, files): (Vec<String>, Vec<String>) = chosen
            .filter(|(_, chosen)| *chosen)
            .map(|(file, _)| file.clone())
            .partition(|file| self.is_secret(file));
        if files.is_empty() {
            return Err(refuse(
                ErrorCode::DeniedByPolicy,
                "these files look like secrets, and secrets are never committed",
            ));
        }
        if files.len() > MAX_FILES {
            return Err(refuse(
                ErrorCode::TooLarge,
                format!(
                    "{} files changed, more than {MAX_FILES}; build output belongs in \
                     .gitignore, or commit fewer paths at a time",
                    files.len()
                ),
            ));
        }
        for file in &files {
            let metadata = self.workspace.dir.symlink_metadata(file);
            if metadata.is_ok_and(|metadata| metadata.len() > MAX_FILE_BYTES) {
                return Err(refuse(
                    ErrorCode::TooLarge,
                    format!("{file} is too large for git; add it to .gitignore"),
                ));
            }
        }
        Ok((files, left_out))
    }

    /// No sandbox, um segredo aparece vazio: gravá-lo apagaria o conteúdo dele no
    /// git. Por isso conta também o destino de um link.
    pub(super) fn is_secret(&self, file: &str) -> bool {
        let path = Path::new(file);
        path.components()
            .any(|part| (self.workspace.is_secret)(&part.as_os_str().to_string_lossy()))
            || self.protected.hidden_files.iter().any(|name| name == path)
            || self
                .protected
                .hidden_directories
                .iter()
                .any(|directory| path.starts_with(directory))
    }

    /// Um filtro, como o do Git LFS, troca o conteúdo por meio de um programa, que
    /// não existe no sandbox: o commit sairia errado.
    fn refuse_filters(&self, files: &[String]) -> Result<(), ToolError> {
        let command = ["check-attr", "-z", "filter"];
        let bytes = self.checked(GitAccess::Read, &command, files)?;
        if parse::has_filter(&bytes).ok_or_else(unexpected)? {
            return Err(runs_programs());
        }
        Ok(())
    }

    pub(super) fn settings(&self) -> Result<Settings, ToolError> {
        let command = ["config", "--list", "-z", "--includes"];
        let bytes = self.checked(GitAccess::Read, &command, &[])?;
        parse::settings(&bytes).ok_or_else(unexpected)
    }

    /// Nome e e-mail do projeto ou, na falta deles, os do usuário.
    fn author(&self) -> Result<(String, String), ToolError> {
        let mut settings = self.settings()?;
        if settings.runs_programs {
            return Err(runs_programs());
        }
        for file in [".gitconfig", ".config/git/config"] {
            if settings.name.is_some() && settings.email.is_some() {
                break;
            }
            let user = self.user_settings(&self.tools.home.join(file))?;
            settings.name = settings.name.or(user.name);
            settings.email = settings.email.or(user.email);
        }
        settings.name.zip(settings.email).ok_or_else(|| {
            refuse(
                ErrorCode::Unavailable,
                "git does not know who the author is. Do not try again: tell the user to run git \
                 config --global user.name \"Name\" and git config --global user.email \"address\"; \
                 GitHub gives a private address in Settings, Emails",
            )
        })
    }

    /// O arquivo pode ter senhas: daqui só saem o nome e o e-mail.
    fn user_settings(&self, file: &Path) -> Result<Settings, ToolError> {
        let Ok(real) = file.canonicalize() else {
            return Ok(Settings::default());
        };
        let path = only_text(&real)?;
        let path = path.to_string_lossy();
        let command = [
            "config",
            "--file",
            &path,
            "-z",
            "--get-regexp",
            r"^user\.(name|email)$",
        ];
        let output = self.run(GitAccess::Read, &command, &[], std::slice::from_ref(&real))?;
        if !output.succeeded {
            return Ok(Settings::default());
        }
        parse::settings(&output.bytes).ok_or_else(unexpected)
    }
}

fn runs_programs() -> ToolError {
    refuse(
        ErrorCode::DeniedByPolicy,
        "this repository runs other programs when it commits, so only the user can commit here",
    )
}

/// `.git` é uma pasta comum do projeto? Um link ou um arquivo leva a outro lugar.
pub(super) fn is_plain(workspace: &Workspace) -> bool {
    let has = |name: &str| workspace.dir.symlink_metadata(name).is_ok();
    workspace
        .dir
        .symlink_metadata(OsStr::new(".git"))
        .is_ok_and(|metadata| metadata.is_dir())
        && has(".git/HEAD")
        && !has(".git/commondir")
}

/// Ainda não há git aqui, nem em uma pasta acima?
pub(super) fn is_missing(workspace: &Workspace) -> bool {
    workspace.dir.symlink_metadata(".git").is_err()
        && !Path::new(workspace.root())
            .ancestors()
            .skip(1)
            .any(|folder| folder.join(".git").exists())
}
