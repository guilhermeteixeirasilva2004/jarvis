//! Roda o binário de verdade, com uma `HOME` própria por teste.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use support::{fresh_home, jarvisd};

#[cfg(test)]
mod support {
    use super::*;

    pub fn fresh_home(test: &str) -> PathBuf {
        let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        home
    }

    pub fn jarvisd(home: &Path) -> Output {
        Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .env_clear()
            .env("HOME", home)
            .output()
            .unwrap()
    }
}

#[test]
fn writes_a_json_log_and_a_metric() {
    let home = fresh_home("writes");
    assert!(jarvisd(&home).status.success());

    let state = home.join(".local/state/jarvis");
    let logs: Vec<PathBuf> = fs::read_dir(state.join("logs"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    // São dois arquivos se a meia-noite cair entre as duas linhas.
    let messages: Vec<String> = logs
        .iter()
        .flat_map(|path| {
            let text = fs::read_to_string(path).unwrap();
            text.lines()
                .map(|line| {
                    let event: serde_json::Value = serde_json::from_str(line).unwrap();
                    event["fields"]["message"].as_str().unwrap().to_owned()
                })
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(messages.len(), 2);
    assert!(messages.contains(&"jarvisd started".to_owned()));
    assert!(messages.contains(&"jarvisd stopped".to_owned()));

    let metrics = state.join("metrics.prom");
    assert!(
        fs::read_to_string(&metrics)
            .unwrap()
            .contains("jarvis_start_duration_seconds ")
    );
    let mode = fs::metadata(&metrics).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn fails_with_a_message_when_home_is_not_absolute() {
    let output = jarvisd(Path::new("relativa"));
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("HOME"));
}

#[test]
fn fails_when_the_state_directory_cannot_be_created() {
    let home = fresh_home("blocked");
    fs::write(home.join(".local"), "sou um arquivo").unwrap();
    assert!(!jarvisd(&home).status.success());
}
