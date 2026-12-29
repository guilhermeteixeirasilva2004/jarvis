//! A interface pelo soquete de verdade. Falsos: o modelo e a janela.

#[cfg(test)]
mod support {
    pub mod window;
}

use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use support::window::{HANG, Window, git, with_window};

const EDIT: &str = r#"{"tool":"edit_file","arguments":{"path":"a.txt","old":"um","new":"dois"}}"#;
const REMEMBER: &str = r#"{"tool":"remember","arguments":{"text":"a porta é 4317"}}"#;
const BRANCH: &str = r#"{"tool":"git_branch","arguments":{"name":"feat/a"}}"#;
const COMMIT: &str = r#"{"tool":"git_commit","arguments":{"message":"feat: a","paths":["a.txt"]}}"#;

#[test]
fn a_change_is_shown_and_can_be_undone() {
    with_window("undo", &[EDIT], |socket, project| {
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let mut window = Window::open(socket, project);
        assert_eq!(mode(socket), 0o600);
        assert_eq!(mode(socket.parent().unwrap()), 0o700);

        window.send(&json!({"type": "confirm_undo"}));
        assert_eq!(window.read()["type"], "error", "nada foi mostrado ainda");
        window.send(&json!({"type": "ask", "text": "troca"}));
        window.until("started");
        let step = window.until("step");
        assert_eq!(step["status"], "ok");
        assert_eq!(step["detail"], "edited a.txt\n");
        let end = window.until("finished");
        assert_eq!(end["answer"], "fim\\u{202e}");
        assert_eq!(fs::read_to_string(project.join("a.txt")).unwrap(), "dois");

        window.send(&json!({"type": "undo"}));
        assert_eq!(window.until("undo_preview")["steps"][0]["path"], "a.txt");
        assert_eq!(fs::read_to_string(project.join("a.txt")).unwrap(), "dois");
        window.send(&json!({"type": "confirm_undo"}));
        assert_eq!(window.until("undone")["left"], json!([]));
        assert_eq!(fs::read_to_string(project.join("a.txt")).unwrap(), "um");
        window.send(&json!({"type": "undo"}));
        window.until("nothing_to_undo");
    });
}

#[test]
fn only_the_answer_to_this_question_counts() {
    with_window("permission", &[REMEMBER, REMEMBER], |socket, project| {
        let mut window = Window::open(socket, project);
        // Respondido antes da pergunta: não vale para ela.
        window.send(&json!({"type": "decide", "id": 99, "answer": "yes"}));
        window.send(&json!({"type": "ask", "text": "lembra"}));
        let first = window.until("permission");
        assert_eq!(first["risk"], "R3");
        assert!(first["arguments"].as_str().unwrap().contains("4317"));
        let id = first["id"].as_u64().unwrap();
        window.send(&json!({"type": "decide", "id": id, "answer": "no"}));
        window.until("permission_closed");
        assert_eq!(window.until("step")["status"], "denied");

        let second = window.until("permission")["id"].as_u64().unwrap();
        assert_ne!(second, id);
        window.send(&json!({"type": "decide", "id": id, "answer": "no"}));
        window.send(&json!({"type": "decide", "id": second, "answer": "yes"}));
        assert_eq!(window.until("step")["status"], "ok");
        window.until("finished");
    });
}

#[test]
fn a_commit_is_shown_file_by_file_and_waits_for_a_yes() {
    let replies = [COMMIT, BRANCH, COMMIT, COMMIT];
    with_window("commit", &replies, |socket, project| {
        git(project, &["init", "--quiet", "--initial-branch=main"]);
        git(project, &["config", "user.name", "Ana"]);
        git(project, &["config", "user.email", "ana@teste"]);
        git(
            project,
            &["commit", "--quiet", "--allow-empty", "-m", "inicio"],
        );
        let mut window = Window::open(socket, project);
        window.send(&json!({"type": "ask", "text": "grava"}));
        // Na `main` nem pergunta.
        let refused = window.until("step");
        assert_eq!(refused["status"], "error");
        assert!(refused["detail"].as_str().unwrap().contains("git_branch"));

        for (answer, status) in [("yes", "ok"), ("no", "denied"), ("yes", "ok")] {
            let question = window.until("permission");
            assert_eq!(question["risk"], "R3");
            if question["tool"] == "git_commit" {
                assert_eq!(question["files"][0]["path"], "a.txt");
                assert_eq!(question["files"][0]["added"], 1);
                assert!(
                    question["files"][0]["diff"]
                        .as_str()
                        .unwrap()
                        .contains("+um")
                );
                let effect = question["effects"][0].as_str().unwrap();
                assert!(effect.contains("feat/a") && effect.contains("Ana <ana@teste>"));
            }
            window.send(&json!({"type": "decide", "id": question["id"], "answer": answer}));
            assert_eq!(window.until("step")["status"], status);
        }
        window.until("finished");
        assert_eq!(
            git(project, &["log", "-1", "--format=%s %D"]),
            "feat: a HEAD -> feat/a"
        );
    });
}

#[test]
fn cancelling_ends_the_task_and_the_conversation_goes_on() {
    with_window("cancel", &[HANG], |socket, project| {
        let mut window = Window::open(socket, project);
        window.send(&json!({"type": "ask", "text": "demora"}));
        window.until("thinking");
        window.send(&json!({"type": "cancel"}));
        assert_eq!(window.until("finished")["stopped"], "cancelado por você");
        window.send(&json!({"type": "ask", "text": "de novo"}));
        assert_eq!(window.until("finished")["stopped"], Value::Null);
    });
}

#[test]
fn a_closed_window_cancels_and_frees_the_place() {
    with_window("closed", &[HANG], |socket, project| {
        let mut first = Window::open(socket, project);
        first.send(&json!({"type": "ask", "text": "demora"}));
        first.until("thinking");
        let mut second = Window::connect(socket);
        assert_eq!(second.read()["type"], "busy");
        assert_eq!(second.0.read(&mut [0; 1]).unwrap(), 0);
        drop(first);

        let started = Instant::now();
        while Window::connect(socket).read()["type"] == "busy" {
            assert!(started.elapsed() < Duration::from_secs(20), "não liberou");
        }
    });
}

#[test]
fn a_bad_message_or_folder_does_not_end_the_conversation() {
    with_window("bad", &[], |socket, project| {
        let mut window = Window::connect(socket);
        window.until("hello");
        for wrong in [
            json!({"type": "ask", "text": "oi"}),
            json!({"type": "approve_all"}),
            json!({"type": "open", "project": project.join("não existe")}),
            // A pasta que contém a pasta pessoal.
            json!({"type": "open", "project": project.parent().unwrap()}),
        ] {
            window.send(&wrong);
            assert_eq!(window.read()["type"], "error", "{wrong}");
        }
        window.send(&json!({"type": "open", "project": project}));
        window.until("ready");
        window.send(&json!({"type": "quit"}));
        assert_eq!(window.read(), Value::Null);
    });
}

#[test]
fn a_conversation_can_be_continued_only_in_its_project() {
    with_window("sessions", &[], |socket, project| {
        let mut window = Window::connect(socket);
        window.until("hello");
        window.send(&json!({"type": "open", "project": project}));
        let first = window.until("ready");
        assert_eq!(first["history"], json!([]));
        window.send(&json!({"type": "sessions"}));
        assert_eq!(
            window.until("sessions")["all"],
            json!([]),
            "vazia não conta"
        );
        window.send(&json!({"type": "ask", "text": "primeiro pedido"}));
        let task = window.until("finished")["task"].clone();
        window.send(&json!({"type": "rate", "task": task, "helped": true}));
        window.send(&json!({"type": "rate", "task": "../x", "helped": true}));
        // Só a segunda deu erro.
        window.until("error");

        window.send(&json!({"type": "open", "project": project}));
        assert_ne!(window.until("ready")["session"], first["session"]);
        window.send(&json!({"type": "sessions"}));
        let all = window.until("sessions")["all"].clone();
        assert_eq!(all[0]["id"], first["session"]);
        assert_eq!(all[0]["title"], "primeiro pedido");
        assert_eq!(all.as_array().unwrap().len(), 1);

        let back = json!({"type": "open", "project": project, "session": first["session"]});
        window.send(&back);
        let again = window.until("ready");
        assert_eq!(again["session"], first["session"]);
        assert_eq!(again["history"][0]["request"], "primeiro pedido");
        assert_eq!(again["history"][0]["answer"], "fim\\u{202e}");
        assert_eq!(again["history"][0]["helped"], true);
        assert_eq!(again["history"][0]["task"], task);

        let other = project.with_file_name("outro");
        fs::create_dir_all(&other).unwrap();
        for wrong in [
            json!({"type": "open", "project": other, "session": first["session"]}),
            json!({"type": "open", "project": project, "session": "../x"}),
        ] {
            window.send(&wrong);
            assert_eq!(window.read()["type"], "error", "{wrong}");
        }

        window.send(&json!({"type": "open", "project": project, "session": first["session"]}));
        window.until("ready");
        let delete = json!({"type": "delete_session", "session": first["session"]});
        window.send(&delete);
        // Era a que estava aberta, então começa outra.
        assert_ne!(window.until("ready")["session"], first["session"]);
        window.send(&json!({"type": "sessions"}));
        assert_eq!(window.until("sessions")["all"], json!([]));
        window.send(&delete);
        window.until("error");
    });
}

#[test]
fn a_rated_task_becomes_a_lesson_only_with_a_yes() {
    let replies = [EDIT, "pronto", "Neste projeto, o texto fica em a.txt."];
    with_window("lesson", &replies, |socket, project| {
        let mut window = Window::open(socket, project);
        window.send(&json!({"type": "ask", "text": "troca"}));
        let task = window.until("finished")["task"].clone();
        window.send(&json!({"type": "rate", "task": task, "helped": true}));
        // Nada do que o modelo escreve aqui pode parecer uma resposta.
        let lesson = window.read();
        assert_eq!(lesson["type"], "lesson");
        assert_eq!(lesson["task"], task);
        assert_eq!(lesson["text"], "Neste projeto, o texto fica em a.txt.");

        let notes = || {
            let database = project
                .parent()
                .unwrap()
                .join("casa/.local/share/nexus/nexus.db");
            let connection = rusqlite::Connection::open(database).unwrap();
            let mut all = connection
                .prepare("SELECT source || ': ' || body FROM memory_notes ORDER BY id")
                .unwrap();
            let rows = all.query_map([], |row| row.get::<_, String>(0)).unwrap();
            rows.map(Result::unwrap).collect::<Vec<_>>()
        };
        assert!(notes().is_empty(), "guardou sem aprovação");
        window.send(&json!({"type": "save_lesson", "text": lesson["text"]}));
        window.until("lesson_saved");
        window.send(&json!({"type": "save_lesson", "text": "não mexa em a.txt"}));
        window.until("lesson_saved");
        window.send(&json!({"type": "save_lesson", "text": "senha: abc"}));
        assert_eq!(window.read()["type"], "error");
        assert_eq!(
            notes(),
            [
                "agent: Neste projeto, o texto fica em a.txt.",
                "user: não mexa em a.txt"
            ]
        );
    });
}

#[test]
fn an_undone_task_is_guessed_as_not_helpful() {
    with_window("undone_guess", &[EDIT], |socket, project| {
        let mut window = Window::open(socket, project);
        window.send(&json!({"type": "open", "project": project}));
        let session = window.until("ready")["session"].clone();
        window.send(&json!({"type": "ask", "text": "troca"}));
        assert_eq!(window.until("finished")["guess"], json!(null));
        window.send(&json!({"type": "undo"}));
        window.until("undo_preview");
        window.send(&json!({"type": "confirm_undo"}));
        window.until("undone");
        window.send(&json!({"type": "open", "project": project, "session": session}));
        let past = window.until("ready")["history"][0].clone();
        assert_eq!(
            (&past["helped"], &past["guess"]),
            (&json!(null), &json!(false))
        );
    });
}
