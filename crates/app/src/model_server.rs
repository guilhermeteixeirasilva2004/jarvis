//! Liga o `llama-server` para a janela, no grupo de memória do Nexus, e o desliga
//! com ela.

use std::ffi::OsString;
use std::io;
use std::net::{SocketAddr, TcpStream};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use nexus_agent_adapters::{CheckError, LlamaServer};

use crate::memory::SLICE;
use crate::paths::Paths;

const UNIT: &str = "nexus-modelo.service";
const POLL: Duration = Duration::from_millis(250);
/// Um disco lento leva mais de um minuto para ler o modelo.
const LOAD_TIMEOUT: Duration = Duration::from_secs(150);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("não consegui ligar o modelo: {0}")]
    Spawn(#[from] io::Error),
    #[error("o modelo fechou ao ligar; veja o motivo com `journalctl --user -u {UNIT}`")]
    Died,
    #[error("o modelo demorou demais para carregar")]
    Timeout,
}

/// O modelo que é desta janela. Sai junto com ela.
pub struct OwnServer(());

impl Drop for OwnServer {
    fn drop(&mut self) {
        // Sem esperar: a janela já fechou, e o systemd termina sozinho.
        if let Err(error) = systemctl(&["--no-block", "stop", UNIT]) {
            tracing::warn!(%error, "model server was left running");
        }
    }
}

fn systemctl(arguments: &[&str]) -> io::Result<bool> {
    let status = Command::new("/usr/bin/systemctl")
        .arg("--user")
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    Ok(status.success())
}

/// Liga o modelo se ninguém atende no endereço, e espera carregar. `None` se ele já
/// estava ligado por outro: então continua ligado depois.
pub fn ensure(
    paths: &Paths,
    address: SocketAddr,
    server: &mut LlamaServer,
    model: &Path,
) -> Result<Option<OwnServer>, StartError> {
    let is_ours = || systemctl(&["is-active", "--quiet", UNIT]);
    if TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).is_ok() {
        // Sobrou de uma janela que caiu.
        return Ok(is_ours()?.then_some(OwnServer(())));
    }
    tracing::info!("starting the model server");
    let started = Command::new("/usr/bin/systemd-run")
        .args(start_arguments(paths))
        .arg(std::env::current_exe()?)
        .arg("modelo")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    // Uma unidade com esse nome ainda pode estar desligando.
    if !started.success() {
        return Err(StartError::Died);
    }
    let own = OwnServer(());
    let begin = Instant::now();
    // Os outros erros de `check` são do modelo, e quem chama os mostra.
    while let Err(CheckError::Offline(..)) = server.check(model) {
        if !is_ours()? {
            return Err(StartError::Died);
        }
        if begin.elapsed() > LOAD_TIMEOUT {
            return Err(StartError::Timeout);
        }
        thread::sleep(POLL);
    }
    metrics::histogram!("nexus_model_load_duration_seconds").record(begin.elapsed().as_secs_f64());
    Ok(Some(own))
}

fn start_arguments(paths: &Paths) -> Vec<OsString> {
    let mut llama = OsString::from("--setenv=LLAMA_DIR=");
    llama.push(&paths.llama);
    vec![
        "--user".into(),
        "--quiet".into(),
        "--collect".into(),
        format!("--unit={UNIT}").into(),
        format!("--slice={SLICE}").into(),
        // Se faltar memória, o modelo morre antes do desktop e depois dos comandos.
        "--property=OOMScoreAdjust=500".into(),
        llama,
        "--".into(),
    ]
}

/// O que muda de uma ligação para outra.
pub struct Launch<'a> {
    pub model: &'a Path,
    pub window_tokens: u32,
    pub layers: u64,
    pub port: u16,
}

/// Troca este processo pelo `llama-server`. Só volta se não deu certo.
#[must_use]
pub fn become_server(paths: &Paths, launch: &Launch<'_>) -> io::Error {
    let programs = paths.llama.join("llama-b13758");
    let mut libraries = programs.clone().into_os_string();
    libraries.push(":");
    libraries.push(
        paths
            .llama
            .join("cudart-llama-b13758-bin-ubuntu-cuda-12.8-x64"),
    );
    Command::new(programs.join("llama-server"))
        .env("LD_LIBRARY_PATH", libraries)
        .arg("-m")
        .arg(launch.model)
        .args(server_arguments(launch))
        .exec()
}

fn server_arguments(launch: &Launch<'_>) -> Vec<String> {
    // Sem os três primeiros limites, o cache de conversas antigas cresceria até 8 GB
    // de RAM. Sem pensar em voz alta, o 9B responde direto no formato do Nexus.
    let fixed = "--cache-ram 0 --sleep-idle-seconds 600 --ctx-checkpoints 8 --reasoning off \
                 -fa on -ctk q8_0 -ctv q8_0 -np 1 --host 127.0.0.1";
    let mut arguments: Vec<String> = fixed.split_whitespace().map(str::to_owned).collect();
    for (name, value) in [
        ("-c", launch.window_tokens.into()),
        ("-ngl", launch.layers),
        ("--port", launch.port.into()),
    ] {
        arguments.extend([name.to_owned(), value.to_string()]);
    }
    arguments
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_only_listens_on_this_machine_and_bounds_its_memory() {
        let arguments = server_arguments(&Launch {
            model: Path::new("/m.gguf"),
            window_tokens: 49_152,
            layers: 33,
            port: 8_080,
        })
        .join(" ");
        for expected in [
            "--host 127.0.0.1",
            "--cache-ram 0",
            "-c 49152",
            "-ngl 33",
            "--port 8080",
        ] {
            assert!(arguments.contains(expected), "{expected}");
        }
    }

    #[test]
    fn the_model_runs_inside_the_memory_group() {
        let paths = Paths::new("/casa".into(), "/run".into());
        let arguments = start_arguments(&paths);
        for expected in ["--slice=nexus.slice", "--property=OOMScoreAdjust=500"] {
            assert!(arguments.contains(&expected.into()), "{expected}");
        }
        assert_eq!(arguments.last(), Some(&"--".into()));
    }
}
