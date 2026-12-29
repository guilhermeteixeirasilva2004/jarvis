use std::cell::RefCell;
use std::fmt::Write as _;
use std::io::{self, BufRead, IsTerminal, Write};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::Duration;

use nexus_kernel::{Clock, Risk};
use nexus_policy_core::{Answer, ApprovalPrompt, ApprovalRequest, Undo, escape_for_terminal};

const POLL: Duration = Duration::from_millis(50);
const QUESTION: &str = "[s] sim, só desta vez   [n] não   [p] parar a tarefa: ";

/// Pergunta no terminal. Só uma resposta clara, digitada depois da pergunta,
/// vale sim.
pub struct TerminalPrompt<'a> {
    lines: &'a Receiver<String>,
    output: RefCell<Box<dyn Write + 'a>>,
    clock: &'a dyn Clock,
    timeout: Duration,
}

/// Linhas digitadas. Sem um terminal, o canal já nasce fechado, e toda pergunta
/// é respondida com não.
#[must_use]
pub fn stdin_lines() -> Receiver<String> {
    let (sender, lines) = channel();
    if io::stdin().is_terminal() {
        // Ler bloqueia, por isso fica em outra thread; ela acaba com o processo.
        thread::spawn(move || {
            for line in io::stdin().lock().lines() {
                match line {
                    Ok(line) => {
                        if sender.send(line).is_err() {
                            break;
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::InvalidData => {}
                    Err(_) => break,
                }
            }
        });
    }
    lines
}

impl<'a> TerminalPrompt<'a> {
    pub fn new(
        lines: &'a Receiver<String>,
        output: Box<dyn Write + 'a>,
        clock: &'a dyn Clock,
        timeout: Duration,
    ) -> Self {
        Self {
            lines,
            output: RefCell::new(output),
            clock,
            timeout,
        }
    }

    fn show(&self, text: &str) -> io::Result<()> {
        let mut output = self.output.borrow_mut();
        output.write_all(text.as_bytes())?;
        output.flush()
    }

    fn wait(&self, started: Duration, is_cancelled: &dyn Fn() -> bool) -> io::Result<Answer> {
        loop {
            if is_cancelled() {
                self.show("\n")?;
                return Ok(Answer::No);
            }
            if self.clock.monotonic().saturating_sub(started) >= self.timeout {
                self.show("\nSem resposta a tempo: contou como não.\n")?;
                return Ok(Answer::No);
            }
            match self.lines.recv_timeout(POLL) {
                Ok(line) => match parse(&line) {
                    Some(answer) => return Ok(answer),
                    None => self.show(QUESTION)?,
                },
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.show("\nSem terminal para responder: contou como não.\n")?;
                    return Ok(Answer::No);
                }
            }
        }
    }
}

impl ApprovalPrompt for TerminalPrompt<'_> {
    fn ask(&self, request: ApprovalRequest<'_>, is_cancelled: &dyn Fn() -> bool) -> Answer {
        let started = self.clock.monotonic();
        // O que foi digitado antes da pergunta não responde a ela.
        while self.lines.try_recv().is_ok() {}
        // Se a pergunta não pôde ser mostrada, ninguém a aprovou.
        self.show(&question(request))
            .and_then(|()| self.wait(started, is_cancelled))
            .unwrap_or(Answer::No)
    }
}

fn parse(line: &str) -> Option<Answer> {
    match line.trim().to_lowercase().as_str() {
        "s" | "sim" => Some(Answer::Yes),
        "n" | "não" | "nao" => Some(Answer::No),
        "p" | "parar" => Some(Answer::Stop),
        _ => None,
    }
}

/// Por que uma ação deste nível pergunta.
#[must_use]
pub fn why(risk: Risk) -> &'static str {
    if risk == Risk::R3 {
        "sai do projeto, usa a rede, guarda uma nota ou grava no git"
    } else {
        "publica, apaga ou descarta algo"
    }
}

fn question(request: ApprovalRequest<'_>) -> String {
    let undo = match request.undo {
        Undo::NotNeeded => "só lê, não há o que desfazer",
        Undo::DeleteNote => "nexusd notas apagar <número>",
        Undo::RestoreFiles => "nexusd desfazer, só para os arquivos do projeto",
        Undo::KeptLocal => "fica só neste computador; quem desfaz é você, pelo git",
        Undo::Impossible => "não dá para desfazer pelo Nexus",
    };
    let mut text = format!(
        "\nO Nexus pede permissão ({}: {})\n",
        request.risk.as_str(),
        why(request.risk)
    );
    // Escrever em `String` não falha.
    let _ = writeln!(text, "  ferramenta: {}", request.tool);
    for effect in request.effects {
        let _ = writeln!(text, "  ação: {effect}");
    }
    for file in request.files {
        let _ = writeln!(
            text,
            "  arquivo: {} (+{} -{})",
            file.path, file.added, file.removed
        );
    }
    let arguments = escape_for_terminal(request.arguments);
    let _ = writeln!(text, "  argumentos: {arguments}");
    let _ = writeln!(text, "  desfazer: {undo}");
    text + QUESTION
}
