//! O servidor externo como processo: uma mensagem JSON por linha, com limite em
//! tudo que chega e em toda espera.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

const POLL: Duration = Duration::from_millis(20);
const MAX_LINE_BYTES: u64 = 1024 * 1024;
/// Mensagens à espera. Cheio, o servidor espera; o Jarvis, não.
const WAITING: usize = 16;
const MAX_ERROR_BYTES: usize = 2_048;

/// Por que não há mais conversa com o servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Broken {
    Closed,
    TimedOut,
    Cancelled,
    /// Não falou o protocolo, ou passou do tamanho.
    Invalid,
}

/// Até quando esperar.
#[derive(Clone, Copy)]
pub(super) struct Wait<'a> {
    pub(super) deadline: Instant,
    pub(super) is_cancelled: &'a dyn Fn() -> bool,
}

pub(super) struct Wire {
    child: Child,
    outgoing: SyncSender<Vec<u8>>,
    incoming: Receiver<Result<Vec<u8>, Broken>>,
    errors: Arc<Mutex<Vec<u8>>>,
}

fn write_all(mut stdin: ChildStdin, lines: &Receiver<Vec<u8>>) {
    while let Ok(line) = lines.recv() {
        if stdin.write_all(&line).and_then(|()| stdin.flush()).is_err() {
            return;
        }
    }
}

fn read_all(stdout: ChildStdout, lines: &SyncSender<Result<Vec<u8>, Broken>>) {
    let mut reader = BufReader::new(stdout);
    loop {
        let mut line = Vec::new();
        let read = reader
            .by_ref()
            .take(MAX_LINE_BYTES + 1)
            .read_until(b'\n', &mut line);
        let too_long = u64::try_from(line.len()).unwrap_or(u64::MAX) > MAX_LINE_BYTES;
        let (message, is_last) = match read {
            Ok(0) | Err(_) => (Err(Broken::Closed), true),
            Ok(_) if too_long => (Err(Broken::Invalid), true),
            Ok(_) => (Ok(line), false),
        };
        if lines.send(message).is_err() || is_last {
            return;
        }
    }
}

/// Guarda o começo e joga fora o resto, para o servidor não travar escrevendo.
fn keep_errors(mut stderr: ChildStderr, kept: &Mutex<Vec<u8>>) {
    let mut part = [0; 1_024];
    while let Ok(size @ 1..) = stderr.read(&mut part) {
        let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
        let room = MAX_ERROR_BYTES.saturating_sub(kept.len()).min(size);
        kept.extend(part.iter().take(room));
    }
}

impl Wire {
    /// `None` se o processo não veio com as três saídas ligadas.
    pub(super) fn new(mut child: Child) -> Option<Self> {
        let (stdin, stdout, stderr) = (
            child.stdin.take()?,
            child.stdout.take()?,
            child.stderr.take()?,
        );
        let (outgoing, to_write) = sync_channel(WAITING);
        let (to_read, incoming) = sync_channel(WAITING);
        let errors = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&errors);
        thread::spawn(move || write_all(stdin, &to_write));
        thread::spawn(move || read_all(stdout, &to_read));
        thread::spawn(move || keep_errors(stderr, &kept));
        Some(Self {
            child,
            outgoing,
            incoming,
            errors,
        })
    }

    pub(super) fn send(&self, message: &Value) -> Result<(), Broken> {
        // O `to_string` do JSON nunca tem quebra de linha.
        let line = format!("{message}\n").into_bytes();
        // Fila cheia: ele não lê o que recebe.
        self.outgoing.try_send(line).map_err(|_| Broken::Closed)
    }

    pub(super) fn receive(&self, wait: Wait<'_>) -> Result<Value, Broken> {
        loop {
            if (wait.is_cancelled)() {
                return Err(Broken::Cancelled);
            }
            let left = wait.deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Broken::TimedOut);
            }
            match self.incoming.recv_timeout(left.min(POLL)) {
                Ok(Ok(line)) if line.trim_ascii().is_empty() => {}
                Ok(Ok(line)) => {
                    return serde_json::from_slice(&line).map_err(|_| Broken::Invalid);
                }
                Ok(Err(broken)) => return Err(broken),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(Broken::Closed),
            }
        }
    }

    /// Ele fechou a saída desde a última conversa?
    pub(super) fn is_closed(&self) -> bool {
        // Entre dois pedidos, o que chega é aviso, que ninguém usa.
        loop {
            match self.incoming.try_recv() {
                Ok(Ok(_)) => {}
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => return true,
                Err(TryRecvError::Empty) => return false,
            }
        }
    }

    /// A última linha que ele escreveu na saída de erros.
    pub(super) fn last_error(&self) -> String {
        let kept = self.errors.lock().unwrap_or_else(PoisonError::into_inner);
        let text = String::from_utf8_lossy(&kept);
        let line = text.lines().rfind(|line| !line.trim().is_empty());
        line.unwrap_or_default().trim().chars().take(200).collect()
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        // O `bwrap` leva junto tudo que estava no sandbox.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
