//! O sinal de verdade. Fica em um arquivo só dele porque vale para o processo.

use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use jarvis_app::Interrupts;

#[test]
fn a_real_ctrl_c_is_received_instead_of_ending_the_process() {
    let interrupts = Interrupts::listen().unwrap();
    assert!(!interrupts.is_leaving());
    let status = Command::new("/usr/bin/kill")
        .args(["-INT", &std::process::id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
    let deadline = Instant::now() + Duration::from_secs(10);
    while !interrupts.is_leaving() {
        assert!(Instant::now() < deadline, "o sinal não chegou");
        thread::yield_now();
    }
}
