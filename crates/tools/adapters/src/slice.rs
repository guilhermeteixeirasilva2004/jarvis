use std::io;
use std::path::Path;
use std::process::Command;

use crate::SandboxError;

const SYSTEMCTL: &str = "/usr/bin/systemctl";

/// Limita a memória somada de tudo que roda no grupo. Vale até reiniciar a
/// máquina e não instala nenhum arquivo na pasta do usuário.
///
/// Perto do teto o sistema freia e recupera memória; nele, mata um programa do
/// grupo, começando pelos comandos.
pub fn limit_slice(slice: &str, runtime: &Path, max_mb: u64) -> Result<(), SandboxError> {
    // Um grupo que ainda não existe não aceita limites.
    systemctl(runtime, &["start", slice])?;
    systemctl(
        runtime,
        &[
            "set-property",
            "--runtime",
            slice,
            &format!("MemoryHigh={}M", max_mb / 100 * 95),
            &format!("MemoryMax={max_mb}M"),
        ],
    )
}

fn systemctl(runtime: &Path, arguments: &[&str]) -> Result<(), SandboxError> {
    let output = Command::new(SYSTEMCTL)
        .arg("--user")
        .args(arguments)
        .env_clear()
        .env("XDG_RUNTIME_DIR", runtime)
        .output()?;
    if output.status.success() {
        return Ok(());
    }
    let reason = String::from_utf8_lossy(&output.stderr);
    Err(SandboxError::Io(io::Error::other(
        reason.trim().chars().take(300).collect::<String>(),
    )))
}
