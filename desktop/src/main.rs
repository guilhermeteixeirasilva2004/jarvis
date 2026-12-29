//! Janela do Nexus. Leva mensagens entre a tela e o `nexusd`, sem decidir nada:
//! permissões, projeto e modelo são assunto dele.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, RunEvent, State};

const POLL: Duration = Duration::from_millis(100);
/// O `nexusd` confere o arquivo do modelo e espera ele carregar na placa.
const START_TIMEOUT: Duration = Duration::from_secs(240);
const QUIT_TIMEOUT: Duration = Duration::from_secs(5);
const MESSAGE: &str = "nexus-message";
const CLOSED: &str = "nexus-closed";

#[derive(Default)]
struct Connection {
    stream: Mutex<Option<UnixStream>>,
    /// O `nexusd` que esta janela ligou, e que deve sair junto com ela.
    daemon: Mutex<Option<Child>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn socket() -> Result<PathBuf, String> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(|dir| PathBuf::from(dir).join("nexus/nexus.sock"))
        .ok_or_else(|| "não achei a pasta de execução do usuário".to_owned())
}

/// `NEXUSD`, ou o programa ao lado desta janela, ou o do `PATH`.
fn daemon_program() -> PathBuf {
    if let Some(program) = std::env::var_os("NEXUSD") {
        return program.into();
    }
    std::env::current_exe()
        .ok()
        .map(|own| own.with_file_name("nexusd"))
        .filter(|program| program.is_file())
        .unwrap_or_else(|| "nexusd".into())
}

fn start_daemon(connection: &Connection) -> Result<UnixStream, String> {
    let socket = socket()?;
    let mut child = Command::new(daemon_program())
        .args(["servir", "--com-a-janela"])
        // Fica aberta dentro do `Child`. Se a janela cair, fecha, e o `nexusd` sai.
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("não consegui ligar o nexusd: {error}"))?;
    let mut errors = child.stderr.take();
    let started = Instant::now();
    loop {
        if let Ok(stream) = UnixStream::connect(&socket) {
            // Continua lendo: um cano cheio travaria o `nexusd`.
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
            return Err("o nexusd demorou demais para abrir".to_owned());
        }
        thread::sleep(POLL);
    }
}

/// Usa o `nexusd` que já estiver ligado, ou liga um.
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
        .ok_or("sem conexão com o nexusd")
        .and_then(|stream| writeln!(stream, "{message}").map_err(|_| "o nexusd fechou"))
        .map_err(str::to_owned)
}

/// Só texto: abrir um programa ou um atalho seria executá-lo.
const TEXT: &[&str] = &[
    "c", "cpp", "css", "csv", "go", "h", "html", "java", "js", "json", "log", "md", "py", "rs",
    "sql", "svg", "toml", "ts", "txt", "xml", "yaml", "yml",
];

/// O arquivo, se for de texto e estiver mesmo dentro do projeto.
fn text_file(project: &Path, path: &Path) -> Result<PathBuf, String> {
    let inside = |path: &Path| path.canonicalize().map_err(|_| "o arquivo não existe mais");
    let project = inside(project)?;
    let file = inside(&project.join(path))?;
    let is_text = file
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| TEXT.contains(&extension.to_ascii_lowercase().as_str()));
    if file.starts_with(&project) && file.is_file() && is_text {
        Ok(file)
    } else {
        Err("só abro arquivos de texto de dentro do projeto".to_owned())
    }
}

/// Abre no programa padrão do usuário, que clicou no nome do arquivo.
#[tauri::command(async)]
fn open_file(project: PathBuf, path: PathBuf) -> Result<(), String> {
    let file = text_file(&project, &path)?;
    let mut opener = Command::new("xdg-open")
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("não consegui abrir o arquivo: {error}"))?;
    // Espera em outra thread, para não deixar um processo morto para trás.
    thread::spawn(move || opener.wait());
    Ok(())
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
        .invoke_handler(tauri::generate_handler![connect, send, open_file])
        .build(tauri::generate_context!())?;
    app.run(|app, event| {
        if matches!(event, RunEvent::Exit) {
            quit(&app.state::<Connection>());
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn only_text_inside_the_project_is_opened() -> Result<(), std::io::Error> {
        let base = std::env::temp_dir().join(format!("nexus-janela-{}", std::process::id()));
        let project = base.join("projeto");
        fs::create_dir_all(project.join("src"))?;
        for file in [
            "projeto/src/a.rs",
            "projeto/x.desktop",
            "projeto/x.sh",
            "fora.txt",
        ] {
            fs::write(base.join(file), "x")?;
        }
        symlink("../fora.txt", project.join("link.txt"))?;
        let opens = |path: &str| text_file(&project, Path::new(path)).is_ok();
        assert!(opens("src/a.rs"));
        for path in [
            "x.desktop",
            "x.sh",
            "src",
            "../fora.txt",
            "link.txt",
            "/etc/fstab",
            "b.rs",
        ] {
            assert!(!opens(path), "{path}");
        }
        fs::remove_dir_all(&base)
    }
}
