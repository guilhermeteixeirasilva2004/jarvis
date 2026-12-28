//! Verificações do repositório. Uso: `cargo run -p xtask -- arch`.

mod files;
mod metadata;
mod rules;

use std::process::ExitCode;

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("uso: xtask arch")]
    Usage,
    #[error("não consegui executar o cargo: {0}")]
    Run(#[from] std::io::Error),
    #[error("cargo metadata falhou:\n{0}")]
    Metadata(String),
    #[error("resposta inesperada do cargo metadata: {0}")]
    Parse(#[from] serde_json::Error),
}

fn arch() -> Result<Vec<String>, Error> {
    let workspace = metadata::load()?;
    let mut violations = rules::check(&workspace);
    violations.extend(files::check(&workspace));
    Ok(violations)
}

fn run() -> Result<Vec<String>, Error> {
    let mut args = std::env::args().skip(1);
    match (args.next().as_deref(), args.next()) {
        (Some("arch"), None) => arch(),
        _ => Err(Error::Usage),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(violations) if violations.is_empty() => {
            println!("arquitetura: ok");
            ExitCode::SUCCESS
        }
        Ok(violations) => {
            for violation in violations {
                eprintln!("arquitetura: {violation}");
            }
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("erro: {error}");
            ExitCode::FAILURE
        }
    }
}
