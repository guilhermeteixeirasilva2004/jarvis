//! O que o modelo não tem como saber sozinho: sem isto, ele inventa a data e não
//! sabe nem qual modelo é.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::config::Config;

const MAX_MODELS: usize = 20;

/// Fatos sobre este momento e este computador. Entram como dado, a cada pedido.
#[must_use]
pub fn facts(config: &Config, models: &Path) -> String {
    let mut text = String::new();
    if let Some(now) = local_time() {
        text.push_str(&format!("now, in the user's time zone: {now}\n"));
    }
    text.push_str(&format!(
        "you are Nexus. The language model that writes your answers is {}, running on this \
         computer through llama.cpp, with a context of {} tokens; a number like 9B in its \
         name means 9 billion parameters\n",
        config.model_name(),
        config.budget.window_tokens
    ));
    let others = other_models(models, &config.model.file);
    if !others.is_empty() {
        text.push_str(&format!("other models saved here: {}\n", others.join(", ")));
    }
    text
}

/// A biblioteca padrão só conhece UTC, e à noite o dia já seria outro.
fn local_time() -> Option<String> {
    let output = Command::new("/usr/bin/date")
        .arg("+%Y-%m-%d %H:%M, %A")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    let text = String::from_utf8(output.stdout).ok()?;
    Some(text.trim().to_owned())
}

fn other_models(folder: &Path, current: &str) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name != current)
        .filter_map(|name| name.strip_suffix(".gguf").map(str::to_owned))
        .collect();
    names.sort();
    names.truncate(MAX_MODELS);
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_learns_the_date_and_which_one_it_is() {
        let folder = std::env::temp_dir().join(format!("nexus-modelos-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        for name in ["m.gguf", "outro-4B.gguf", "leia.txt"] {
            fs::write(folder.join(name), "").unwrap();
        }
        let config = Config::parse(&format!(
            "[models.roles.principal]\nfile = \"m.gguf\"\nsha256 = \"{}\"\n",
            "a".repeat(64)
        ))
        .unwrap();
        let text = facts(&config, &folder);
        fs::remove_dir_all(&folder).unwrap();
        let mut lines = text.lines();
        let now = lines.next().unwrap();
        assert!(now.starts_with("now, in the user's time zone: 2") && now.ends_with("day"));
        assert!(text.contains("writes your answers is m, running"));
        assert!(text.ends_with("other models saved here: outro-4B\n"));
    }
}
