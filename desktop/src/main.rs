//! Janela do Jarvis. Leva mensagens entre a tela e o `jarvisd`, sem decidir nada:
//! permissões, projeto e modelo são assunto dele.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, RunEvent, State};

const POLL: Duration = Duration::from_millis(100);
/// O primeiro início confere o arquivo inteiro do modelo.
const START_TIMEOUT: Duration = Duration::from_secs(90);
const QUIT_TIMEOUT: Duration = Duration::from_secs(5);
const MESSAGE: &str = "jarvis-message";
const CLOSED: &str = "jarvis-closed";

#[derive(Default)]
struct Connection {
    stream: Mutex<Option<UnixStream>>,
    /// O `jarvisd` que esta janela ligou, e que deve sair junto com ela.
    daemon: Mutex<Option<Child>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn socket() -> Result<PathBuf, String> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(|dir| PathBuf::from(dir).join("jarvis/jarvis.sock"))
        .ok_or_else(|| "não achei a pasta de execução do usuário".to_owned())
}

/// `JARVISD`, ou o programa ao lado desta janela, ou o do `PATH`.
fn daemon_program() -> PathBuf {
    if let Some(program) = std::env::var_os("JARVISD") {
        return program.into();
    }
    std::env::current_exe()
        .ok()
        .map(|own| own.with_file_name("jarvisd"))
        .filter(|program| program.is_file())
        .unwrap_or_else(|| "jarvisd".into())
}

fn start_daemon(connection: &Connection) -> Result<UnixStream, String> {
    let socket = socket()?;
    let mut child = Command::new(daemon_program())
        .arg("servir")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("não consegui ligar o jarvisd: {error}"))?;
    let mut errors = child.stderr.take();
    let started = Instant::now();
    loop {
        if let Ok(stream) = UnixStream::connect(&socket) {
            // Continua lendo: um cano cheio travaria o `jarvisd`.
            if let Some(mut errors) = errors {
                thread::spawn(move || io::copy(&mut errors, &mut io::stderr()));
            }
            *lock(&connection.daemon) = Some(child);
            return Ok(stream);
        }
        if let Ok(Some(_)) = child.try_wait() {
            let mut why = String::new();
            if let Some(errors) = &mut errors {
                let _ = errors.take(4_096).read_to_string(&mut why);
            }
            return Err(why.trim().to_owned());
        }
        if started.elapsed() > START_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err("o jarvisd demorou demais para abrir".to_owned());
        }
        thread::sleep(POLL);
    }
}

/// Usa o `jarvisd` que já estiver ligado, ou liga um.
#[tauri::command(async)]
fn connect(app: AppHandle, connection: State<'_, Connection>) -> Result<(), String> {
    let mut current = lock(&connection.stream);
    if let Some(old) = current.take() {
        let _ = old.shutdown(std::net::Shutdown::Both);
    }
    let stream = match UnixStream::connect(socket()?) {
        Ok(stream) => stream,
        Err(_) => start_daemon(&connection)?,
    };
    let reader = stream.try_clone().map_err(|error| error.to_string())?;
    *current = Some(stream);
    thread::spawn(move || {
        for line in BufReader::new(reader).lines() {
            let Ok(line) = line else { break };
            let _ = app.emit(MESSAGE, line);
        }
        let _ = app.emit(CLOSED, ());
    });
    Ok(())
}

/// Uma mensagem inteira. Vira uma linha só, para uma não se passar por duas.
#[tauri::command]
fn send(message: serde_json::Value, connection: State<'_, Connection>) -> Result<(), String> {
    lock(&connection.stream)
        .as_mut()
        .ok_or("sem conexão com o jarvisd")
        .and_then(|stream| writeln!(stream, "{message}").map_err(|_| "o jarvisd fechou"))
        .map_err(str::to_owned)
}

fn quit(connection: &Connection) {
    let stream = lock(&connection.stream).take();
    let Some(mut daemon) = lock(&connection.daemon).take() else {
        return;
    };
    if let Some(mut stream) = stream {
        let _ = writeln!(stream, r#"{{"type":"quit"}}"#);
    }
    let started = Instant::now();
    while started.elapsed() < QUIT_TIMEOUT {
        if !matches!(daemon.try_wait(), Ok(None)) {
            return;
        }
        thread::sleep(POLL);
    }
    let _ = daemon.kill();
    let _ = daemon.wait();
}

fn main() -> Result<(), tauri::Error> {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Connection::default())
        .invoke_handler(tauri::generate_handler![connect, send])
        .build(tauri::generate_context!())?;
    app.run(|app, event| {
        if matches!(event, RunEvent::Exit) {
            quit(&app.state::<Connection>());
        }
    });
    Ok(())
}
