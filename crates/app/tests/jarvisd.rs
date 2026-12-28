//! Roda o binário de verdade, com uma `HOME` própria por teste.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use support::{fresh_home, jarvisd, ready_home, stderr};

// printf 'modelo' | sha256sum
const MODEL_SHA256: &str = "8cce676e2f83bf17677057a2ed35e199bb465755e22987c1cff8c9e8bcd1e480";

#[cfg(test)]
mod support {
    use super::*;

    pub fn fresh_home(test: &str) -> PathBuf {
        let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        home
    }

    /// `HOME` com configuração e um modelo de mentira.
    pub fn ready_home(test: &str) -> PathBuf {
        let home = fresh_home(test);
        let (config, models) = (
            home.join(".config/jarvis"),
            home.join(".local/share/jarvis/models"),
        );
        fs::create_dir_all(&config).unwrap();
        fs::create_dir_all(&models).unwrap();
        fs::set_permissions(&config, fs::Permissions::from_mode(0o700)).unwrap();
        let file = config.join("config.toml");
        fs::write(
            &file,
            format!("[models.roles.principal]\nfile = \"m.gguf\"\nsha256 = \"{MODEL_SHA256}\"\n"),
        )
        .unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        fs::write(models.join("m.gguf"), "modelo").unwrap();
        home
    }

    pub fn jarvisd(home: &Path) -> Output {
        Command::new(env!("CARGO_BIN_EXE_jarvisd"))
            .env_clear()
            .env("HOME", home)
            .output()
            .unwrap()
    }

    pub fn stderr(output: &Output) -> String {
        assert!(!output.status.success());
        String::from_utf8_lossy(&output.stderr).into_owned()
    }
}

#[test]
fn writes_a_json_log_and_a_metric() {
    let home = ready_home("writes");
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
    assert!(stderr(&jarvisd(Path::new("relativa"))).contains("HOME"));
}

#[test]
fn fails_without_a_configuration() {
    let home = fresh_home("no_config");
    assert!(stderr(&jarvisd(&home)).contains("config.toml"));
}

#[test]
fn refuses_a_configuration_others_can_change() {
    let home = ready_home("open_config");
    let dir = home.join(".config/jarvis");
    let file = dir.join("config.toml");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o620)).unwrap();
    assert!(stderr(&jarvisd(&home)).contains("outro usuário"));

    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o777)).unwrap();
    assert!(stderr(&jarvisd(&home)).contains("outro usuário"));
}

#[test]
fn refuses_a_changed_model_even_after_approving_it() {
    let home = ready_home("changed_model");
    assert!(jarvisd(&home).status.success());
    // Mesmo tamanho: só o conteúdo e o `ctime` mudam.
    fs::write(home.join(".local/share/jarvis/models/m.gguf"), "mod3lo").unwrap();
    assert!(stderr(&jarvisd(&home)).contains("SHA-256"));
}

#[test]
fn fails_when_the_state_directory_cannot_be_created() {
    let home = ready_home("blocked");
    fs::write(home.join(".local/state"), "sou um arquivo").unwrap();
    assert!(stderr(&jarvisd(&home)).contains("telemetria"));
}
