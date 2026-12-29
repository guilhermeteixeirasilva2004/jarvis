//! Lê o que o git escreve. O que não está no formato esperado vale `None`: na
//! dúvida, não há commit.

use nexus_kernel::FileChange;

/// O que a pergunta mostra de cada arquivo, e de todos juntos.
const MAX_DIFF_LINES: usize = 400;
const MAX_DIFF_BYTES: usize = 24 * 1024;
const MAX_ALL_DIFFS: usize = 256 * 1024;

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Status {
    /// O último commit. `None` se ainda não há nenhum.
    pub(super) base: Option<String>,
    /// `None` se não está em um branch.
    pub(super) branch: Option<String>,
    pub(super) changed: Vec<String>,
    pub(super) conflicts: bool,
}

/// `git status --porcelain=v2 --branch -z --no-renames`
pub(super) fn status(bytes: &[u8]) -> Option<Status> {
    let mut status = Status::default();
    let mut has_base = false;
    for record in records(bytes)? {
        let (kind, rest) = record.split_once(' ')?;
        match kind {
            "#" => match rest.split_once(' ')? {
                ("branch.oid", "(initial)") => has_base = true,
                ("branch.oid", id) if is_id(id) => {
                    has_base = true;
                    status.base = Some(id.to_owned());
                }
                ("branch.head", "(detached)") => {}
                ("branch.head", name) => status.branch = Some(name.to_owned()),
                ("branch.oid", _) => return None,
                _ => {}
            },
            // Os campos têm número fixo, e só o caminho pode ter espaços.
            "1" => status.changed.push(rest.splitn(8, ' ').nth(7)?.to_owned()),
            // Um repositório dentro do projeto termina em `/`; o commit é dele.
            "?" if rest.ends_with('/') => {}
            "?" => status.changed.push(rest.to_owned()),
            "u" => status.conflicts = true,
            _ => return None,
        }
    }
    // O git separa os novos dos alterados; quem lê a pergunta, não.
    status.changed.sort_unstable();
    has_base.then_some(status)
}

/// Textos separados por `\0`.
pub(super) fn records(bytes: &[u8]) -> Option<Vec<&str>> {
    let text = str::from_utf8(bytes).ok()?;
    if text.is_empty() {
        return Some(Vec::new());
    }
    Some(text.strip_suffix('\0')?.split('\0').collect())
}

/// Um hash do git, e nada mais.
pub(super) fn id(bytes: &[u8]) -> Option<String> {
    let text = str::from_utf8(bytes).ok()?.trim_end();
    is_id(text).then(|| text.to_owned())
}

fn is_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Nome e e-mail, e se algo na configuração executa programas durante um commit.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Settings {
    pub(super) name: Option<String>,
    pub(super) email: Option<String>,
    pub(super) runs_programs: bool,
    /// Endereços do `origin`, inclusive um só de envio.
    pub(super) origins: Vec<String>,
}

/// `git config --list -z`: `chave\nvalor` em cada registro.
pub(super) fn settings(bytes: &[u8]) -> Option<Settings> {
    let mut settings = Settings::default();
    for record in records(bytes)? {
        // Uma chave sem valor vale `true`.
        let (key, value) = record.split_once('\n').unwrap_or((record, ""));
        let key = key.to_ascii_lowercase();
        let filter = key.starts_with("filter.")
            && [".clean", ".smudge", ".process"]
                .iter()
                .any(|end| key.ends_with(end));
        // `core.worktree` leva os arquivos para outra pasta.
        if filter || key.starts_with("hook.") || key == "core.worktree" {
            settings.runs_programs = true;
        }
        let value = value.trim();
        if !value.is_empty() {
            match key.as_str() {
                "user.name" => settings.name = Some(value.to_owned()),
                "user.email" => settings.email = Some(value.to_owned()),
                "remote.origin.url" | "remote.origin.pushurl" => {
                    settings.origins.push(value.to_owned());
                }
                _ => {}
            }
        }
    }
    Some(settings)
}

/// `git check-attr -z filter`: algum arquivo passa por um programa?
pub(super) fn has_filter(bytes: &[u8]) -> Option<bool> {
    let records = records(bytes)?;
    let mut any = false;
    for group in records.chunks(3) {
        let [_, _, value] = group else { return None };
        any |= !matches!(*value, "unspecified" | "unset");
    }
    Some(any)
}

/// Um arquivo e tudo que muda nele, ainda inteiro.
pub(super) struct Patch<'a> {
    pub(super) path: &'a str,
    text: String,
}

/// Junta os nomes de `git diff --name-only -z` com as partes de `git diff`, que
/// saem na mesma ordem.
pub(super) fn patches<'a>(names: &'a [u8], diff: &[u8]) -> Option<Vec<Patch<'a>>> {
    let names = records(names)?;
    let diff = String::from_utf8_lossy(diff);
    let mut parts: Vec<String> = Vec::new();
    for line in diff.split_inclusive('\n') {
        // Dentro de uma parte, toda linha do arquivo começa com ` `, `+` ou `-`.
        if line.starts_with("diff --git ") {
            parts.push(String::new());
        }
        parts.last_mut()?.push_str(line);
    }
    (names.len() == parts.len()).then(|| {
        names
            .into_iter()
            .zip(parts)
            .map(|(path, text)| Patch { path, text })
            .collect()
    })
}

impl Patch<'_> {
    /// Do primeiro `@@` em diante. Vazio em um arquivo binário ou se só mudou a
    /// permissão.
    fn body(&self) -> &str {
        self.text
            .find("\n@@")
            .and_then(|start| self.text.get(start + 1..))
            .unwrap_or_default()
    }

    pub(super) fn added(&self) -> impl Iterator<Item = &str> {
        self.body()
            .lines()
            .filter_map(|line| line.strip_prefix('+'))
    }

    fn change(&self, room: &mut usize) -> FileChange {
        let removed = self.body().lines().filter(|line| line.starts_with('-'));
        FileChange {
            path: self.path.to_owned(),
            added: self.added().count(),
            removed: removed.count(),
            diff: self.shown(room),
        }
    }

    fn shown(&self, room: &mut usize) -> String {
        let body = self.body();
        if body.is_empty() {
            let binary = self.text.contains("\nBinary files ");
            let note = if binary {
                "(arquivo binário)"
            } else {
                "(sem linhas para mostrar)"
            };
            return note.to_owned();
        }
        let mut limit = MAX_DIFF_BYTES.min(*room);
        let mut shown = String::new();
        for line in body.lines().take(MAX_DIFF_LINES) {
            let Some(left) = limit.checked_sub(line.len() + 1) else {
                break;
            };
            limit = left;
            shown.push_str(line);
            shown.push('\n');
        }
        *room = room.saturating_sub(shown.len());
        let hidden = body.lines().count() - shown.lines().count();
        if hidden > 0 {
            shown.push_str(&format!("(mais {hidden} linhas que não aparecem aqui)"));
        }
        shown
    }
}

pub(super) fn changes(patches: &[Patch<'_>]) -> Vec<FileChange> {
    let mut room = MAX_ALL_DIFFS;
    patches
        .iter()
        .map(|patch| patch.change(&mut room))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn a_status_has_the_branch_and_every_path() {
        let text = format!(
            "# branch.oid {ID}\0# branch.head feat/x\0# branch.upstream origin/x\0\
             1 .M N... 100644 100644 100644 {ID} {ID} src/com espaço.rs\0\
             ? novo\nlinha\0? outro-repo/\0"
        );
        let status = status(text.as_bytes()).unwrap();
        assert_eq!(status.base.as_deref(), Some(ID));
        assert_eq!(status.branch.as_deref(), Some("feat/x"));
        assert_eq!(status.changed, ["novo\nlinha", "src/com espaço.rs"]);
        assert!(!status.conflicts);
    }

    #[test]
    fn a_new_or_detached_repository_is_recognized() {
        let new = status(b"# branch.oid (initial)\0# branch.head main\0").unwrap();
        assert_eq!((new.base, new.branch), (None, Some("main".to_owned())));
        let text = format!("# branch.oid {ID}\0# branch.head (detached)\0u UU x\0");
        let detached = status(text.as_bytes()).unwrap();
        assert!(detached.branch.is_none() && detached.conflicts);
    }

    /// Qualquer pedaço cortado ou trocado de uma saída boa: nunca quebra, e um
    /// aviso do git no meio nunca vira nome de arquivo.
    #[test]
    fn broken_output_is_refused() {
        let good = format!("# branch.oid {ID}\0# branch.head x\0? a\0");
        for end in 0..good.len() {
            let _ = status(&good.as_bytes()[..end]);
            let mut changed = good.clone().into_bytes();
            changed[end] = 0xff;
            assert_eq!(status(&changed), None);
        }
        for bad in [
            "",
            "warning: x\n",
            "# branch.head x\0",
            "# branch.oid zz\0",
            "1 curto\0",
        ] {
            assert_eq!(status(bad.as_bytes()), None, "{bad}");
        }
        let noisy = format!("warning: x\n{good}");
        assert_eq!(status(noisy.as_bytes()), None);
        assert_eq!(id(b"fatal: x"), None);
        assert_eq!(id(format!("{ID}\n").as_bytes()).as_deref(), Some(ID));
    }

    #[test]
    fn settings_that_run_programs_are_noticed() {
        let plain = settings(b"user.name\nAna B\0user.email\na@b\0core.bare\nfalse\0").unwrap();
        assert_eq!(plain.name.as_deref(), Some("Ana B"));
        assert_eq!(plain.email.as_deref(), Some("a@b"));
        assert!(!plain.runs_programs);
        for bad in [
            "filter.x.y.clean\ncmd\0",
            "Filter.x.process\ncmd\0",
            "hook.x.command\ncmd\0",
            "core.worktree\n/tmp\0",
        ] {
            assert!(settings(bad.as_bytes()).unwrap().runs_programs, "{bad}");
        }
        assert_eq!(has_filter(b"a\0filter\0unspecified\0"), Some(false));
        assert_eq!(has_filter(b"a\0filter\0lfs\0"), Some(true));
        assert_eq!(has_filter(b"a\0filter\0"), None);
    }

    #[test]
    fn each_file_gets_its_own_lines() {
        let diff = "diff --git a/a b/a\nindex 1..2\n--- a/a\n+++ b/a\n@@ -1,2 +1,2 @@\n x\n\
                    -diff --git a/z b/z\n+++ novo\n\
                    diff --git a/b b/b\nindex 1..2\nBinary files a/b and b/b differ\n";
        let all = patches(b"a\0b\0", diff.as_bytes()).unwrap();
        assert_eq!(all[0].added().collect::<Vec<_>>(), ["++ novo"]);
        let changes = changes(&all);
        assert_eq!((changes[0].added, changes[0].removed), (1, 1));
        assert!(changes[0].diff.starts_with("@@ -1,2") && !changes[0].diff.contains("+++ b/a"));
        assert_eq!(changes[1].diff, "(arquivo binário)");
        assert!(patches(b"a\0", diff.as_bytes()).is_none());
        assert!(patches(b"a\0b\0", b"warning: x\n").is_none());
    }

    #[test]
    fn a_huge_change_is_cut_and_says_so() {
        let lines = "+x\n".repeat(MAX_DIFF_LINES + 5);
        let diff = format!("diff --git a/a b/a\n@@ -0,0 +1 @@\n{lines}");
        let all = patches(b"a\0", diff.as_bytes()).unwrap();
        let change = &changes(&all)[0];
        assert_eq!(change.added, MAX_DIFF_LINES + 5);
        assert!(
            change
                .diff
                .ends_with("(mais 6 linhas que não aparecem aqui)")
        );
    }
}
