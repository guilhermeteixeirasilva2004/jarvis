//! Roda o binário de verdade, com uma `HOME` própria por teste.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;

use support::{fresh_home, nexusd, ready_home, serve_props, stderr};

// printf 'modelo' | sha256sum
const MODEL_SHA256: &str = "8cce676e2f83bf17677057a2ed35e199bb465755e22987c1cff8c9e8bcd1e480";

#[cfg(test)]
mod support {
    use super::*;

    pub fn fresh_home(test: &str) -> PathBuf {
        let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("nexusd_{test}"));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        home
    }

    /// `HOME` com configuração e um modelo de mentira.
    pub fn ready_home(test: &str) -> PathBuf {
        let home = fresh_home(test);
        let (config, models) = (
            home.join(".config/nexus"),
            home.join(".local/share/nexus/models"),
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

    /// Finge ser o `llama-server` com o modelo de `ready_home`, e aponta a
    /// configuração para ele.
    pub fn serve_props(home: &Path) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let file = home.join(".config/nexus/config.toml");
        let text = fs::read_to_string(&file).unwrap();
        let address = listener.local_addr().unwrap();
        fs::write(
            &file,
            format!("[models]\nendpoint = \"http://{address}\"\n{text}"),
        )
        .unwrap();
        let model = home.join(".local/share/nexus/models/m.gguf");
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let _ = stream.read(&mut [0; 4096]).unwrap();
                let body = serde_json::json!({
                    "model_path": model, "default_generation_settings": {"n_ctx": 32768}
                });
                write!(stream, "HTTP/1.1 200 OK\r\n\r\n{body}").unwrap();
            }
        });
    }

    pub fn nexusd(home: &Path) -> Output {
        Command::new(env!("CARGO_BIN_EXE_nexusd"))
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
    serve_props(&home);
    assert!(nexusd(&home).status.success());

    let state = home.join(".local/state/nexus");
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
    assert_eq!(messages.len(), 4);
    assert!(messages.contains(&"database migrated".to_owned()));
    assert!(messages.contains(&"model server ready".to_owned()));
    assert!(messages.contains(&"nexusd started".to_owned()));
    assert!(messages.contains(&"nexusd stopped".to_owned()));

    let metrics = state.join("metrics.prom");
    assert!(
        fs::read_to_string(&metrics)
            .unwrap()
            .contains("nexus_start_duration_seconds ")
    );
    let mode = fs::metadata(&metrics).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn fails_with_a_message_when_home_is_not_absolute() {
    assert!(stderr(&nexusd(Path::new("relativa"))).contains("HOME"));
}

#[test]
fn fails_without_a_configuration() {
    let home = fresh_home("no_config");
    assert!(stderr(&nexusd(&home)).contains("config.toml"));
}

#[test]
fn explains_how_to_start_the_model_server() {
    let home = ready_home("offline");
    // Porta reservada e fechada em seguida: ninguém escuta nela.
    let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr();
    let file = home.join(".config/nexus/config.toml");
    let text = fs::read_to_string(&file).unwrap();
    let endpoint = format!("[models]\nendpoint = \"http://{}\"\n", free.unwrap());
    fs::write(&file, endpoint + &text).unwrap();
    assert!(stderr(&nexusd(&home)).contains("just modelo"));
}

#[test]
fn refuses_a_configuration_others_can_change() {
    let home = ready_home("open_config");
    let dir = home.join(".config/nexus");
    let file = dir.join("config.toml");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o620)).unwrap();
    assert!(stderr(&nexusd(&home)).contains("outro usuário"));

    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o777)).unwrap();
    assert!(stderr(&nexusd(&home)).contains("outro usuário"));
}

#[test]
fn refuses_a_changed_model_even_after_approving_it() {
    let home = ready_home("changed_model");
    serve_props(&home);
    assert!(nexusd(&home).status.success());
    // Mesmo tamanho: só o conteúdo e o `ctime` mudam.
    fs::write(home.join(".local/share/nexus/models/m.gguf"), "mod3lo").unwrap();
    assert!(stderr(&nexusd(&home)).contains("SHA-256"));
}

#[test]
fn fails_when_the_state_directory_cannot_be_created() {
    let home = ready_home("blocked");
    fs::write(home.join(".local/state"), "sou um arquivo").unwrap();
    assert!(stderr(&nexusd(&home)).contains("telemetria"));
}

#[test]
fn refuses_to_start_with_a_changed_audit() {
    let home = ready_home("changed_audit");
    serve_props(&home);
    assert!(nexusd(&home).status.success());
    let head = home.join(".local/share/nexus/audit/head");
    fs::write(head, format!("1 {}\n", "0".repeat(64))).unwrap();
    assert!(stderr(&nexusd(&home)).contains("auditoria foi alterada"));
}

#[test]
fn warns_about_an_action_cut_by_a_crash_only_once() {
    let home = ready_home("crash");
    serve_props(&home);
    assert!(nexusd(&home).status.success());
    let database = home.join(".local/share/nexus/nexus.db");
    rusqlite::Connection::open(database)
        .unwrap()
        .execute_batch(
            r#"INSERT INTO agent_sessions VALUES ('s', '/p', '2999-01-01T00:00:00.000Z');
            INSERT INTO agent_tasks VALUES
              ('t', 's', 'arruma', 'm', 'v1', NULL, '2999-01-01T00:00:00.000Z', NULL, NULL, 0);
            INSERT INTO agent_steps VALUES
              ('t', 1, 'a', 'run_command', '{"program":"cargo"}', 'unknown', '', NULL, 0, 0, 0);"#,
        )
        .unwrap();
    let warnings = |home: &Path| {
        let output = nexusd(home);
        assert!(output.status.success());
        String::from_utf8(output.stderr).unwrap()
    };
    let warning = warnings(&home);
    assert!(warning.contains("arruma") && warning.contains(r#"run_command {"program":"cargo"}"#));
    assert_eq!(warnings(&home), "");
}

#[test]
fn starting_deletes_only_what_has_expired() {
    let home = ready_home("expired");
    serve_props(&home);
    assert!(nexusd(&home).status.success());
    let data = home.join(".local/share/nexus");
    let database = rusqlite::Connection::open(data.join("nexus.db")).unwrap();
    database
        .execute_batch(
            "INSERT INTO agent_sessions VALUES ('s', '/p', '2001-01-01T00:00:00.000Z');
            INSERT INTO agent_tasks VALUES
              ('velha', 's', 'p', 'm', 'v1', 'completed', '2001-01-01T00:00:00.000Z',
               '2001-01-01T00:00:00.000Z', NULL, 0);
            INSERT INTO agent_sessions VALUES ('vazia', '/p', '2001-01-01T00:00:00.000Z');",
        )
        .unwrap();
    let files = ["artifacts/velho", "snapshots/velho", "artifacts/novo"].map(|f| data.join(f));
    for path in &files {
        fs::write(path, "x").unwrap();
    }
    for old in &files[..2] {
        let file = fs::File::open(old).unwrap();
        file.set_modified(std::time::UNIX_EPOCH).unwrap();
    }
    assert!(nexusd(&home).status.success());
    let left: String = database
        .query_row(
            "SELECT group_concat(session.id || ' ' || task.id)
             FROM agent_sessions AS session LEFT JOIN agent_tasks AS task",
            [],
            |row| row.get(0),
        )
        .unwrap();
    // A conversa antiga fica; a vazia e os arquivos vencidos, não.
    assert_eq!(left, "s velha");
    assert_eq!(files.map(|path| path.exists()), [false, false, true]);
}

#[test]
fn talking_needs_a_terminal() {
    let home = ready_home("no_terminal");
    let output = Command::new(env!("CARGO_BIN_EXE_nexusd"))
        .arg("conversar")
        .env_clear()
        .env("HOME", &home)
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(stderr(&output).contains("terminal"));
}

#[test]
fn undoing_shows_the_changes_and_waits_for_a_yes() {
    let home = fresh_home("undo");
    let project = home.join("projeto");
    fs::create_dir_all(&project).unwrap();
    let undo = |answer: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_nexusd"))
            .arg("desfazer")
            .current_dir(&project)
            .env_clear()
            .env("HOME", &home)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // Sem pergunta, ele pode sair antes de ler.
        let _ = child.stdin.take().unwrap().write_all(answer.as_bytes());
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    };
    assert!(undo("s\n").contains("Nada para desfazer"));

    fs::write(project.join("novo"), "x").unwrap();
    let records = home.join(".local/share/nexus/snapshots/records");
    fs::create_dir_all(&records).unwrap();
    // printf 'x' | sha256sum
    let hash = "2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881";
    let mode = fs::metadata(project.join("novo"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    let record = serde_json::json!({
        "project": project, "title": "python3 -c x", "content": {"changes": [{
            "path": "novo", "before": null, "after": {"file": {"hash": hash, "mode": mode}}
        }]}
    });
    fs::write(records.join("a.json"), record.to_string()).unwrap();
    for refused in ["n\n", "\n", ""] {
        assert!(undo(refused).contains("Nada foi mudado"), "{refused:?}");
        assert!(project.join("novo").exists());
    }
    let shown = undo("s\n");
    assert!(
        shown.contains("python3 -c x") && shown.contains("apaga: novo"),
        "{shown}"
    );
    assert!(!project.join("novo").exists());
}
