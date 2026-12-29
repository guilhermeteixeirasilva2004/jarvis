//! Só para os testes deste módulo. Em uso, o `jarvisd` faz este papel.

use std::process::ExitCode;

fn main() -> ExitCode {
    jarvis_tools_adapters::run_confined(std::env::args_os().skip(2))
}
