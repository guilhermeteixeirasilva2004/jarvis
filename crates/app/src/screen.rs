use std::cell::RefCell;
use std::io::{self, Write};

use jarvis_agent_adapters::Live;
use jarvis_policy_core::escape_for_terminal;

const WAITING: &str = "  pensando...";
/// Volta ao começo da linha e apaga o que havia nela.
const ERASE_LINE: &str = "\r\u{1b}[K";
/// Alinhado com o texto depois de `  1. `.
const TOOL_INDENT: &str = "     ";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum State {
    /// No começo de uma linha.
    #[default]
    Idle,
    Waiting,
    Tool,
    Answer,
}

/// A tela da conversa, com a resposta aparecendo aos poucos.
pub struct Screen(RefCell<Inner>);

struct Inner {
    output: Box<dyn Write>,
    state: State,
    /// Ações mostradas no pedido atual.
    actions: u32,
    /// A resposta final já apareceu, e não deve ser repetida.
    answered: bool,
    speed: Option<f64>,
}

impl Screen {
    pub fn new(output: Box<dyn Write>) -> Self {
        Self(RefCell::new(Inner {
            output,
            state: State::Idle,
            actions: 0,
            answered: false,
            speed: None,
        }))
    }

    /// Uma tela fechada não pode derrubar a tarefa no meio, então falha ao
    /// escrever aqui é ignorada; a conversa percebe ao pedir a próxima linha.
    pub fn live(&self, event: &Live) {
        let mut inner = self.0.borrow_mut();
        let _ = inner.live(event);
        let _ = inner.output.flush();
    }

    /// Uma linha inteira, abaixo do que estiver sendo escrito.
    pub fn line(&self, text: &str) {
        let mut inner = self.0.borrow_mut();
        let _ = inner.end_line();
        let _ = writeln!(inner.output, "{text}");
    }

    /// A pergunta por um pedido novo.
    pub(crate) fn ask(&self) -> io::Result<()> {
        let mut inner = self.0.borrow_mut();
        inner.end_line()?;
        inner.actions = 0;
        write!(inner.output, "\nvocê> ")?;
        inner.output.flush()
    }

    /// Fecha um pedido que não chegou a uma resposta. O que apareceu até ali não
    /// conta como uma.
    pub(crate) fn stop(&self, why: &str) {
        self.0.borrow_mut().answered = false;
        self.finish(&format!("[{why}]"));
    }

    /// Fecha o pedido. Só escreve a resposta se ela não apareceu aos poucos.
    pub(crate) fn finish(&self, answer: &str) {
        let mut inner = self.0.borrow_mut();
        let _ = inner.finish(answer);
    }
}

impl Inner {
    fn live(&mut self, event: &Live) -> io::Result<()> {
        match event {
            Live::Started => {
                self.end_line()?;
                self.answered = false;
                self.speed = None;
                self.state = State::Waiting;
                write!(self.output, "{WAITING}")
            }
            Live::Answer(text) => {
                if self.state != State::Answer {
                    self.end_line()?;
                    write!(self.output, "\njarvis> ")?;
                    self.state = State::Answer;
                    self.answered = true;
                }
                write!(self.output, "{}", visible(text, ""))
            }
            Live::Tool(text) => {
                if self.state != State::Tool {
                    self.end_line()?;
                    self.actions += 1;
                    write!(self.output, "  {}. ", self.actions)?;
                    self.state = State::Tool;
                }
                write!(self.output, "{}", visible(text, TOOL_INDENT))
            }
            Live::Finished { writing, .. } => {
                self.speed = *writing;
                self.end_line()
            }
        }
    }

    fn end_line(&mut self) -> io::Result<()> {
        match std::mem::take(&mut self.state) {
            State::Idle => Ok(()),
            State::Waiting => write!(self.output, "{ERASE_LINE}"),
            State::Tool | State::Answer => writeln!(self.output),
        }
    }

    fn finish(&mut self, answer: &str) -> io::Result<()> {
        self.end_line()?;
        if !std::mem::take(&mut self.answered) {
            writeln!(self.output, "\njarvis> {}", visible(answer, ""))?;
        }
        if let Some(speed) = self.speed.take() {
            writeln!(self.output, "        ({speed:.0} tokens por segundo)")?;
        }
        Ok(())
    }
}

/// O texto vem do modelo ou de um arquivo: só a quebra de linha passa.
pub(crate) fn visible(text: &str, indent: &str) -> String {
    text.split('\n')
        .map(|line| escape_for_terminal(&line.replace('\t', "    ")))
        .collect::<Vec<_>>()
        .join(&format!("\n{indent}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    struct Shared(Rc<RefCell<Vec<u8>>>);

    impl Write for Shared {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.borrow_mut().write(bytes)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn shown(run: impl FnOnce(&Screen)) -> String {
        let bytes = Rc::new(RefCell::default());
        run(&Screen::new(Box::new(Shared(Rc::clone(&bytes)))));
        String::from_utf8(bytes.take())
            .unwrap()
            .replace(&format!("{WAITING}{ERASE_LINE}"), "")
    }

    fn done(speed: f64) -> Live {
        Live::Finished {
            reading: None,
            writing: Some(speed),
        }
    }

    #[test]
    fn a_streamed_answer_is_written_once() {
        let text = shown(|screen| {
            screen.live(&Live::Started);
            screen.live(&Live::Answer("olá\n".to_owned()));
            screen.live(&Live::Answer("vo\u{1b}[2Jcê".to_owned()));
            screen.live(&done(31.4));
            screen.finish("olá\nvocê");
        });
        assert_eq!(
            text,
            "\njarvis> olá\nvo\\u{1b}[2Jcê\n        (31 tokens por segundo)\n"
        );
    }

    #[test]
    fn actions_are_numbered_and_followed_by_their_result() {
        let text = shown(|screen| {
            for name in ["a ", "b "] {
                screen.live(&Live::Started);
                screen.live(&Live::Tool(name.to_owned()));
                screen.live(&Live::Tool("{x\ny}".to_owned()));
                screen.line("     ok");
            }
        });
        assert_eq!(
            text,
            "  1. a {x\n     y}\n     ok\n  2. b {x\n     y}\n     ok\n"
        );
    }

    #[test]
    fn a_cancelled_answer_says_so() {
        let text = shown(|screen| {
            screen.live(&Live::Started);
            screen.live(&Live::Answer("met".to_owned()));
            screen.stop("parou");
        });
        assert_eq!(text, "\njarvis> met\n\njarvis> [parou]\n");
    }

    #[test]
    fn an_answer_that_did_not_count_does_not_hide_the_real_ending() {
        let text = shown(|screen| {
            screen.live(&Live::Started);
            screen.live(&Live::Answer("meta".to_owned()));
            screen.live(&Live::Started);
            screen.finish("[parou]");
        });
        assert_eq!(text, "\njarvis> meta\n\njarvis> [parou]\n");
    }
}
