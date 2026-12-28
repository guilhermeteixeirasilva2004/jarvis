use std::path::Path;

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use jarvis_kernel::{ErrorCode, ToolError};
use jarvis_tools_core::RunLimits;

use crate::Workspace;
use crate::workspace::{io_error, refuse};

const MAX_DEPTH: usize = 64;
const MAX_GITIGNORE_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Directory,
    File,
    /// Link, pipe ou outro. É listado, mas nunca seguido.
    Other,
}

#[derive(Debug, Default)]
pub(crate) struct Found {
    pub(crate) entries: Vec<(String, Kind)>,
    /// Havia mais do que o limite.
    pub(crate) incomplete: bool,
}

impl Workspace {
    /// Tudo dentro de `start`, em ordem. Pula `.git`, segredos e o que o
    /// `.gitignore` ignora.
    pub(crate) fn walk(
        &self,
        start: &str,
        max_entries: usize,
        limits: RunLimits<'_>,
    ) -> Result<Found, ToolError> {
        let mut walk = Walk {
            workspace: self,
            max_entries,
            limits,
            rules: Vec::new(),
            found: Found::default(),
        };
        // As regras das pastas acima também valem aqui dentro.
        if start != "." {
            walk.enter_rules("");
            let mut above = String::new();
            for part in Path::new(start).parent().into_iter().flatten() {
                join(&mut above, &part.to_string_lossy());
                walk.enter_rules(&above);
            }
        }
        walk.directory(if start == "." { "" } else { start }, 0)?;
        Ok(walk.found)
    }
}

struct Walk<'a> {
    workspace: &'a Workspace,
    max_entries: usize,
    limits: RunLimits<'a>,
    rules: Vec<Gitignore>,
    found: Found,
}

fn join(path: &mut String, name: &str) {
    if !path.is_empty() {
        path.push('/');
    }
    path.push_str(name);
}

impl Walk<'_> {
    fn enter_rules(&mut self, directory: &str) {
        let mut file = directory.to_owned();
        join(&mut file, ".gitignore");
        let mut builder = GitignoreBuilder::new(directory);
        if let Ok(text) = self.workspace.read_text(&file, MAX_GITIGNORE_BYTES) {
            for line in text.lines() {
                // Linha inválida é ignorada, como o git faz.
                let _ = builder.add_line(None, line);
            }
        }
        self.rules
            .push(builder.build().unwrap_or_else(|_| Gitignore::empty()));
    }

    fn is_ignored(&self, path: &str, is_directory: bool) -> bool {
        // A regra mais próxima do arquivo vence.
        self.rules
            .iter()
            .rev()
            .map(|rules| rules.matched(path, is_directory))
            .find(|matched| !matched.is_none())
            .is_some_and(|matched| matched.is_ignore())
    }

    fn directory(&mut self, directory: &str, depth: usize) -> Result<(), ToolError> {
        let opened = if directory.is_empty() { "." } else { directory };
        let mut children = Vec::new();
        for entry in self
            .workspace
            .dir
            .read_dir(opened)
            .map_err(|error| io_error(&error))?
        {
            if (self.limits.is_cancelled)() {
                return Err(refuse(ErrorCode::Unavailable, "cancelled"));
            }
            if children.len() >= self.max_entries {
                self.found.incomplete = true;
                break;
            }
            let entry = entry.map_err(|error| io_error(&error))?;
            let file_type = entry.file_type().map_err(|error| io_error(&error))?;
            // Um nome fora de UTF-8 não poderia ser pedido de volta.
            if let Ok(name) = entry.file_name().into_string() {
                let kind = if file_type.is_dir() {
                    Kind::Directory
                } else if file_type.is_file() {
                    Kind::File
                } else {
                    Kind::Other
                };
                children.push((name, kind));
            }
        }
        children.sort_by(|one, other| one.0.cmp(&other.0));

        self.enter_rules(directory);
        for (name, kind) in children {
            let mut path = directory.to_owned();
            join(&mut path, &name);
            if name == ".git"
                || (self.workspace.is_secret)(&name)
                || self.is_ignored(&path, kind == Kind::Directory)
            {
                continue;
            }
            if self.found.entries.len() >= self.max_entries {
                self.found.incomplete = true;
                break;
            }
            self.found.entries.push((path.clone(), kind));
            if kind == Kind::Directory {
                if depth < MAX_DEPTH {
                    self.directory(&path, depth + 1)?;
                } else {
                    self.found.incomplete = true;
                }
            }
        }
        self.rules.pop();
        Ok(())
    }
}
