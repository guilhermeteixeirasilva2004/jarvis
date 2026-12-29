use jarvis_kernel::{ErrorCode, ToolError};
use jarvis_tools_core::{RunLimits, ToolOutput};

use crate::file_tools::FileTools;
use crate::walk::Kind;
use crate::workspace::refuse;

/// Uma linha achada pela busca não precisa caber inteira.
const MAX_MATCH_CHARS: usize = 200;

/// Junta linhas até o limite e conta as que ficaram de fora.
struct Lines {
    output: ToolOutput,
    max_bytes: usize,
    shown: usize,
    omitted: usize,
}

impl Lines {
    const fn new(max_bytes: usize) -> Self {
        Self {
            output: ToolOutput {
                text: String::new(),
                truncated: false,
                artifact: None,
            },
            max_bytes,
            shown: 0,
            omitted: 0,
        }
    }

    fn push(&mut self, line: &str) {
        let fits = self.output.text.len() + line.len() < self.max_bytes;
        if self.omitted == 0 && fits {
            self.output.text.push_str(line);
            self.output.text.push('\n');
            self.shown += 1;
        } else {
            self.omitted += 1;
        }
    }

    fn finish(mut self, hint: &str) -> ToolOutput {
        if self.omitted > 0 {
            self.output.truncated = true;
            let note = format!("[... {} lines omitted{hint} ...]\n", self.omitted);
            self.output.text.push_str(&note);
        }
        self.output
    }
}

/// Linhas onde `wanted` começa, uma vez cada. Ele pode ter várias linhas.
fn matches<'a>(text: &'a str, wanted: &str) -> Vec<(usize, &'a str)> {
    let mut found: Vec<(usize, &str)> = Vec::new();
    let (mut number, mut counted) = (1, 0);
    for (position, _) in text.match_indices(wanted) {
        let before = text.get(counted..position).unwrap_or_default();
        number += before.matches('\n').count();
        counted = position;
        if found.last().is_none_or(|(last, _)| *last != number) {
            let (head, tail) = text.split_at(position);
            let start = head.rfind('\n').map_or(0, |end| end + 1);
            let end = position + tail.find('\n').unwrap_or(tail.len());
            found.push((number, text.get(start..end).unwrap_or_default()));
        }
    }
    found
}

impl FileTools {
    pub(crate) fn list(&self, path: &str, limits: RunLimits<'_>) -> Result<ToolOutput, ToolError> {
        let found = self.workspace.walk(path, self.limits.max_entries, limits)?;
        let mut lines = Lines::new(self.limits.max_output_bytes);
        for (path, kind) in &found.entries {
            match kind {
                Kind::Directory => lines.push(&format!("{path}/")),
                Kind::File => lines.push(path),
                Kind::Other => lines.push(&format!("{path} (link or special file)")),
            }
        }
        if found.entries.is_empty() {
            lines.push("the directory is empty");
        }
        let mut output = lines.finish("; list a subdirectory");
        if found.incomplete {
            output.truncated = true;
            output
                .text
                .push_str("[... too many files; list a subdirectory ...]\n");
        }
        Ok(output)
    }

    pub(crate) fn read(
        &self,
        path: &str,
        start_line: usize,
        max_lines: usize,
    ) -> Result<ToolOutput, ToolError> {
        let text = self.workspace.read_text(path, self.limits.max_file_bytes)?;
        if text.is_empty() {
            return Ok(ToolOutput {
                text: "the file is empty\n".to_owned(),
                truncated: false,
                artifact: None,
            });
        }
        let total = text.lines().count();
        if start_line == 0 || start_line > total {
            return Err(refuse(
                ErrorCode::InvalidArguments,
                format!("start_line must be between 1 and {total}"),
            ));
        }
        let mut lines = Lines::new(self.limits.max_output_bytes);
        for line in text.lines().skip(start_line - 1).take(max_lines) {
            lines.push(line);
        }
        // Uma única linha gigante: mostra o começo dela.
        if lines.shown == 0
            && let Some(line) = text.lines().nth(start_line - 1)
        {
            let end = line.floor_char_boundary(self.limits.max_output_bytes);
            return Ok(ToolOutput {
                text: format!(
                    "{}\n[... the rest of line {start_line} omitted; it has {} bytes ...]\n",
                    line.get(..end).unwrap_or_default(),
                    line.len()
                ),
                truncated: true,
                artifact: None,
            });
        }
        if start_line == 1 && lines.shown == total {
            self.seen.whole(path, &text);
        }
        let next = start_line + lines.shown;
        lines.omitted = (total + 1).saturating_sub(next);
        Ok(lines.finish(&format!("; continue with start_line {next}")))
    }

    pub(crate) fn search(
        &self,
        path: &str,
        wanted: &str,
        limits: RunLimits<'_>,
    ) -> Result<ToolOutput, ToolError> {
        let is_file = self
            .workspace
            .dir
            .metadata(path)
            .is_ok_and(|metadata| metadata.is_file());
        let (files, incomplete) = if is_file {
            (vec![path.to_owned()], false)
        } else {
            let found = self.workspace.walk(path, self.limits.max_entries, limits)?;
            let files = found
                .entries
                .into_iter()
                .filter(|(_, kind)| *kind == Kind::File)
                .map(|(path, _)| path)
                .collect();
            (files, found.incomplete)
        };

        let mut lines = Lines::new(self.limits.max_output_bytes);
        for file in files {
            if (limits.is_cancelled)() {
                return Err(refuse(ErrorCode::Unavailable, "cancelled"));
            }
            // Binário, grande demais ou sem permissão: não há o que mostrar.
            let Ok(text) = self.workspace.read_text(&file, self.limits.max_file_bytes) else {
                continue;
            };
            for (number, line) in matches(&text.replace("\r\n", "\n"), wanted) {
                let shown: String = line.trim().chars().take(MAX_MATCH_CHARS).collect();
                lines.push(&format!("{file}:{number}: {shown}"));
            }
        }
        if lines.shown == 0 && lines.omitted == 0 {
            lines.push("no matches");
        }
        let mut output = lines.finish("; search a subdirectory or a longer text");
        if incomplete {
            output.truncated = true;
            output
                .text
                .push_str("[... too many files, some were not searched ...]\n");
        }
        Ok(output)
    }
}
