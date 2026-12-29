use std::cell::RefCell;
use std::io::{self, Write};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use nexus_kernel::{FileChange, ManualClock, Risk, Timestamp};
use nexus_policy_adapters::TerminalPrompt;
use nexus_policy_core::{Answer, ApprovalPrompt, ApprovalRequest, Undo};

pub const TIMEOUT: Duration = Duration::from_secs(300);

/// Uma pessoa que só digita a próxima resposta quando vê a pergunta.
pub struct Terminal {
    clock: ManualClock,
    keyboard: Option<Sender<String>>,
    lines: RefCell<Option<Receiver<String>>>,
    replies: RefCell<Vec<String>>,
    screen: RefCell<String>,
    /// Quanto ela demora em cada pergunta.
    pub pause: Duration,
    pub cancelled: bool,
    pub broken_screen: bool,
}

struct Screen<'a>(&'a Terminal);

impl Write for Screen<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0.broken_screen {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let text = str::from_utf8(bytes).unwrap();
        self.0.screen.borrow_mut().push_str(text);
        if text.contains("[s] sim") {
            self.0.clock.advance(self.0.pause);
            if let Some(reply) = self.0.replies.borrow_mut().pop() {
                self.0.type_now(&reply);
            }
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Terminal {
    pub fn typing(replies: &[&str]) -> Self {
        let (keyboard, lines) = channel();
        Self {
            clock: ManualClock::new(Timestamp::from_millis(0)),
            keyboard: Some(keyboard),
            lines: RefCell::new(Some(lines)),
            replies: RefCell::new(replies.iter().rev().map(|r| (*r).to_owned()).collect()),
            screen: RefCell::default(),
            pause: Duration::from_secs(1),
            cancelled: false,
            broken_screen: false,
        }
    }

    pub fn type_now(&self, line: &str) {
        self.keyboard
            .as_ref()
            .unwrap()
            .send(line.to_owned())
            .unwrap();
    }

    pub fn disconnect(&mut self) {
        self.keyboard = None;
    }

    pub fn ask(&self, arguments: &str) -> Answer {
        let lines = self.lines.borrow_mut().take().unwrap();
        let prompt = TerminalPrompt::new(&lines, Box::new(Screen(self)), &self.clock, TIMEOUT);
        let request = ApprovalRequest {
            tool: &"read_file".parse().unwrap(),
            risk: Risk::R3,
            arguments,
            effects: &["ler /tmp/x".to_owned()],
            files: &[FileChange {
                path: "src/a.rs".to_owned(),
                added: 2,
                removed: 1,
                diff: String::new(),
            }],
            undo: Undo::NotNeeded,
        };
        prompt.ask(request, &|| self.cancelled)
    }

    pub fn shown(&self) -> String {
        self.screen.borrow().clone()
    }
}
