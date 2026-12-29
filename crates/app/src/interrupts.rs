use std::io::{self, Read};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use nexus_agent_core::CancelToken;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

/// Como o shell informa um programa encerrado por Ctrl+C.
const INTERRUPTED: i32 = 130;

/// O que cada Ctrl+C quer dizer: o primeiro cancela a tarefa, e o seguinte, ou
/// um sem tarefa, sai da conversa.
#[derive(Debug, Clone, Default)]
pub struct Interrupts(Arc<Mutex<State>>);

#[derive(Debug, Default)]
struct State {
    task: Option<CancelToken>,
    leaving: bool,
}

impl Interrupts {
    /// Passa a receber o Ctrl+C deste processo, que deixa de encerrá-lo. Um pedido
    /// do sistema para encerrar sai de forma ordenada, desligando o modelo.
    pub fn listen() -> io::Result<Self> {
        let interrupts = Self::default();
        let mut signals = Signals::new([SIGINT, SIGTERM, SIGHUP])?;
        let pressed = interrupts.clone();
        thread::Builder::new()
            .name("interrupts".to_owned())
            .spawn(move || {
                for signal in signals.forever() {
                    if signal != SIGINT {
                        pressed.leave();
                    } else if pressed.press() {
                        std::process::exit(INTERRUPTED);
                    }
                }
            })?;
        Ok(interrupts)
    }

    /// Encerra quando `pipe` fechar. A janela segura a outra ponta: se ela cair, o
    /// sistema fecha, e o Nexus não fica ligado sozinho.
    pub fn leave_when_closed(&self, mut pipe: impl Read + Send + 'static) -> io::Result<()> {
        let interrupts = self.clone();
        thread::Builder::new()
            .name("window-gone".to_owned())
            .spawn(move || {
                let _ = io::copy(&mut pipe, &mut io::sink());
                interrupts.leave();
            })?;
        Ok(())
    }

    /// Um Ctrl+C. `true` se a tarefa não para nem assim, e resta encerrar o
    /// processo à força.
    pub fn press(&self) -> bool {
        let mut state = self.state();
        match &state.task {
            Some(task) if !task.is_cancelled() => {
                task.cancel();
                false
            }
            Some(_) if state.leaving => true,
            _ => {
                state.leaving = true;
                false
            }
        }
    }

    /// Cancela a tarefa, se houver uma, sem sair.
    pub(crate) fn cancel_task(&self) {
        if let Some(task) = &self.state().task {
            task.cancel();
        }
    }

    /// Cancela a tarefa e encerra.
    pub(crate) fn leave(&self) {
        self.cancel_task();
        self.state().leaving = true;
    }

    pub(crate) fn begin_task(&self) -> CancelToken {
        let task = CancelToken::default();
        self.state().task = Some(task.clone());
        task
    }

    pub(crate) fn end_task(&self) {
        self.state().task = None;
    }

    #[must_use]
    pub fn is_leaving(&self) -> bool {
        self.state().leaving
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_press_goes_one_step_further() {
        let interrupts = Interrupts::default();
        let task = interrupts.begin_task();
        assert!(!interrupts.press());
        assert!(task.is_cancelled() && !interrupts.is_leaving());
        assert!(!interrupts.press());
        assert!(interrupts.is_leaving());
        assert!(interrupts.press());
        interrupts.end_task();
        assert!(!interrupts.press(), "sem tarefa, sai do jeito normal");
    }

    #[test]
    fn a_closed_window_cancels_the_task_and_leaves() {
        let interrupts = Interrupts::default();
        let task = interrupts.begin_task();
        let (window, pipe) = std::os::unix::net::UnixStream::pair().unwrap();
        interrupts.leave_when_closed(pipe).unwrap();
        assert!(!interrupts.is_leaving());
        drop(window);
        while !interrupts.is_leaving() {
            thread::yield_now();
        }
        assert!(task.is_cancelled());
    }

    #[test]
    fn a_new_task_does_not_start_cancelled() {
        let interrupts = Interrupts::default();
        interrupts.begin_task();
        interrupts.press();
        interrupts.end_task();
        assert!(!interrupts.begin_task().is_cancelled());
        assert!(!interrupts.is_leaving());
    }

    #[test]
    fn without_a_task_the_first_press_leaves() {
        let interrupts = Interrupts::default();
        assert!(!interrupts.press());
        assert!(interrupts.is_leaving());
    }
}
