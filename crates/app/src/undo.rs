//! `jarvisd desfazer`: volta a última ação do Jarvis no projeto da pasta atual.

use std::io::{self, BufRead, Write};
use std::time::SystemTime;

use jarvis_policy_core::escape_for_terminal;
use jarvis_tools_adapters::{History, Problem, Summary, Undo, UndoStep, Workspace};

const MAX_SHOWN: usize = 30;

/// Mostra o que vai mudar, pergunta e desfaz.
pub fn undo(
    history: &History,
    workspace: &Workspace,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
) -> io::Result<()> {
    let Some(action) = history.last_action(workspace)? else {
        return writeln!(output, "Nada para desfazer neste projeto.");
    };
    describe(&action, output)?;
    write!(output, "Desfazer? [s] sim   [n] não: ")?;
    output.flush()?;
    let mut answer = String::new();
    input.read_line(&mut answer)?;
    if !matches!(answer.trim().to_lowercase().as_str(), "s" | "sim") {
        return writeln!(output, "Nada foi mudado.");
    }
    let left = history.undo(workspace, action)?;
    if left.is_empty() {
        return writeln!(output, "Desfeito.");
    }
    writeln!(output, "Desfeito, menos:")?;
    list(&left, output)
}

fn describe(action: &Undo, output: &mut dyn Write) -> io::Result<()> {
    let title: String = action.title.chars().take(200).collect();
    writeln!(
        output,
        "Última ação, {}: {}",
        ago(action.when),
        escape_for_terminal(&title)
    )?;
    if action.interrupted {
        writeln!(
            output,
            "O Jarvis parou no meio dela. Tudo que mudou no projeto desde então vai voltar, \
             inclusive o que você mudou."
        )?;
    }
    list(&action.steps, output)
}

fn list(steps: &[UndoStep], output: &mut dyn Write) -> io::Result<()> {
    for step in steps.iter().take(MAX_SHOWN) {
        let path = escape_for_terminal(&step.path().to_string_lossy());
        let what = match step.problem {
            Some(problem) => format!("fica como está: {path} ({})", reason(problem)),
            None if step.deletes() => format!("apaga: {path}"),
            None => format!("recupera: {path}"),
        };
        writeln!(output, "  {what}")?;
    }
    if steps.len() > MAX_SHOWN {
        writeln!(output, "  e mais {}", steps.len() - MAX_SHOWN)?;
    }
    Ok(())
}

pub(crate) const fn reason(problem: Problem) -> &'static str {
    match problem {
        Problem::ChangedLater => "mudou depois dessa ação",
        Problem::Secret => "guarda segredos, e o Jarvis nunca copia o conteúdo",
        Problem::LostCopy => "a cópia se perdeu",
        Problem::Failed => "não consegui mudar",
    }
}

pub(crate) fn ago(when: SystemTime) -> String {
    let minutes = SystemTime::now()
        .duration_since(when)
        .map_or(0, |passed| passed.as_secs() / 60);
    match minutes {
        0 => "agora há pouco".to_owned(),
        1..60 => format!("há {minutes} min"),
        60..1_440 => format!("há {} h", minutes / 60),
        _ => format!("há {} dias", minutes / 1_440),
    }
}

/// Uma linha para a conversa. `None` se o comando não mudou nada.
#[must_use]
pub fn changed(summary: &Summary) -> Option<String> {
    let parts: Vec<_> = [
        ("criou", &summary.created),
        ("mudou", &summary.modified),
        ("apagou", &summary.deleted),
        ("não pôde mudar os testes, que voltaram:", &summary.restored),
    ]
    .into_iter()
    .filter(|(_, paths)| !paths.is_empty())
    .map(|(what, paths)| match paths.as_slice() {
        [path] => format!("{what} {}", escape_for_terminal(&path.to_string_lossy())),
        _ => format!("{what} {} itens", paths.len()),
    })
    .collect();
    (!parts.is_empty()).then(|| {
        format!(
            "     {} (para voltar, saia e rode: jarvisd desfazer)",
            parts.join(", ")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_changes_fit_in_one_line() {
        assert_eq!(changed(&Summary::default()), None);
        let summary = Summary {
            created: vec!["a\u{1b}[2J".into()],
            modified: vec![],
            deleted: vec!["b".into(), "c".into()],
            restored: vec![],
        };
        assert_eq!(
            changed(&summary).unwrap(),
            "     criou a\\u{1b}[2J, apagou 2 itens (para voltar, saia e rode: jarvisd desfazer)"
        );
    }
}
