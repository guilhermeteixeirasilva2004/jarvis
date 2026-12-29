//! Risco de um caminho, olhando só o texto. Links simbólicos são resolvidos
//! depois, por quem abre o arquivo.

use jarvis_kernel::Risk;

use crate::Rules;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    Read,
    Write,
}

/// Pastas e arquivos de credenciais, em qualquer lugar do caminho.
const SECRET_NAMES: &[&str] = &[
    ".aws",
    ".azure",
    ".docker",
    ".git-credentials",
    ".gnupg",
    ".kube",
    ".mozilla",
    ".netrc",
    ".password-store",
    ".pgpass",
    ".pki",
    ".ssh",
    "chromium",
    "gcloud",
    "google-chrome",
    "id_ecdsa",
    "id_ed25519",
    "id_rsa",
    "keyrings",
];

/// Pastas do sistema com segredos, dispositivos ou controle do kernel.
const FORBIDDEN_ROOTS: &[&str] = &[
    "/boot",
    "/dev",
    "/etc/gshadow",
    "/etc/shadow",
    "/etc/ssh",
    "/etc/sudoers",
    "/etc/sudoers.d",
    "/proc",
    "/root",
    "/run",
    "/sys",
    "/var/run",
];

/// Pastas do próprio Jarvis, dentro da pasta pessoal. Alterar a configuração
/// seria alterar a política.
const JARVIS_DIRS: &[&str] = &[
    ".config/jarvis",
    ".local/share/jarvis",
    ".local/state/jarvis",
];

pub(crate) fn classify(rules: &Rules, path: &str, access: Access) -> Risk {
    if path.chars().any(char::is_control) || mentions_secret(path) {
        return Risk::R5;
    }
    let absolute = resolve(rules, path);
    let forbidden = FORBIDDEN_ROOTS
        .iter()
        .any(|root| is_inside(&absolute, &normalize(root)))
        || JARVIS_DIRS.iter().any(|dir| {
            let dir = normalize(&format!("{}/{dir}", rules.home));
            // Mexer em uma pasta acima também alcança a do Jarvis.
            is_inside(&absolute, &dir) || (access == Access::Write && is_inside(&dir, &absolute))
        });
    if forbidden {
        return Risk::R5;
    }
    let workspace = normalize(&rules.workspace);
    if !is_inside(&absolute, &workspace) {
        return Risk::R3;
    }
    match access {
        Access::Read => Risk::R0,
        // Um gancho dentro de `.git` executaria código fora do sandbox.
        Access::Write
            if absolute
                .iter()
                .any(|part| part.eq_ignore_ascii_case(".git")) =>
        {
            Risk::R5
        }
        Access::Write => Risk::R1,
    }
}

/// O caminho que será mesmo tocado, sem `..` nem `~`.
pub(crate) fn absolute(rules: &Rules, path: &str) -> String {
    format!("/{}", resolve(rules, path).join("/"))
}

/// Um caminho dentro de um texto maior, como `--saida=/tmp/x`, sai do projeto?
pub(crate) fn leaves_workspace(rules: &Rules, text: &str) -> bool {
    let workspace = normalize(&rules.workspace);
    pieces(text)
        .filter(|piece| piece.starts_with(['/', '~']) || piece.contains(".."))
        .any(|piece| !is_inside(&resolve(rules, piece), &workspace))
}

/// Algum pedaço do texto leva a algo que nunca pode ser tocado?
pub(crate) fn reaches_forbidden(rules: &Rules, text: &str) -> bool {
    mentions_secret(text)
        || pieces(text)
            .filter(|piece| piece.contains('/'))
            .any(|piece| classify(rules, piece, Access::Read) == Risk::R5)
}

/// O texto cita um arquivo ou pasta de credenciais?
#[must_use]
pub fn mentions_secret(text: &str) -> bool {
    pieces(text).flat_map(|piece| piece.split('/')).any(|name| {
        let name = name.to_ascii_lowercase();
        SECRET_NAMES.contains(&name.as_str()) || is_env_file(&name)
    })
}

/// `.env` e variantes guardam senhas; os modelos de exemplo, não.
fn is_env_file(name: &str) -> bool {
    name.strip_prefix(".env").is_some_and(|rest| {
        rest.is_empty()
            || (rest.starts_with('.') && ![".example", ".sample", ".template"].contains(&rest))
    })
}

/// Quebra um argumento onde um caminho pode começar ou terminar.
fn pieces(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || "=:,;'\"`()[]{}<>|&$@".contains(c))
        .filter(|piece| !piece.is_empty())
}

fn resolve(rules: &Rules, path: &str) -> Vec<String> {
    if path.starts_with('/') {
        normalize(path)
    } else if path == "~" || path.starts_with("~/") {
        normalize(&path.replacen('~', &rules.home, 1))
    } else if path.starts_with('~') {
        // `~outro` é a pasta de outra pessoa.
        normalize(&format!("/home/{}", path.trim_start_matches('~')))
    } else {
        normalize(&format!("{}/{path}", rules.workspace))
    }
}

/// Partes do caminho absoluto, com `.` e `..` resolvidos.
fn normalize(path: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            name => parts.push(name.to_owned()),
        }
    }
    parts
}

fn is_inside(path: &[String], dir: &[String]) -> bool {
    path.starts_with(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules() -> Rules {
        Rules {
            workspace: "/home/u/proj".to_owned(),
            home: "/home/u".to_owned(),
            server_tools: std::collections::BTreeMap::new(),
            allowed_programs: vec![],
        }
    }

    fn check(risk: Risk, access: Access, paths: &[&str]) {
        for path in paths {
            assert_eq!(classify(&rules(), path, access), risk, "{access:?} {path}");
        }
    }

    #[test]
    fn inside_the_project() {
        let paths = [
            "src/lib.rs",
            "",
            ".",
            "./a/../b",
            "/home/u/proj/a",
            "a/../../proj/b",
            ".env.example",
            "environment.rs",
            ".gitignore",
        ];
        check(Risk::R0, Access::Read, &paths);
        check(Risk::R1, Access::Write, &paths);
        check(Risk::R0, Access::Read, &[".git/HEAD"]);
    }

    #[test]
    fn outside_the_project_asks() {
        let paths = [
            "../outro",
            "a/../../x",
            "/home/u/projeto2/a",
            "/tmp/x",
            "~/notas.txt",
            "~maria/x",
            "/etc/hostname",
            "/devel",
            "/home/u/.config/outro",
        ];
        check(Risk::R3, Access::Read, &paths);
        check(Risk::R3, Access::Write, &paths);
    }

    #[test]
    fn secrets_and_system_are_forbidden() {
        let paths = [
            "~/.ssh/id_rsa",
            "/home/u/.ssh",
            "../.ssh/config",
            "/HOME/u/.SSH/x",
            "copia/id_rsa",
            ".env",
            "app/.env.production",
            "/proc/self/environ",
            "/etc/shadow",
            "/dev/sda",
            "/tmp/../proc/1/mem",
            "/var/run/docker.sock",
            "~/.config/jarvis/config.toml",
            "../.local/share/jarvis/audit",
            "a\0b",
            "a\nb",
            "a\u{1b}[2Jb",
        ];
        check(Risk::R5, Access::Read, &paths);
        check(Risk::R5, Access::Write, &paths);
    }

    #[test]
    fn git_internals_and_parents_of_the_policy_cannot_be_written() {
        let paths = [
            ".git",
            ".git/hooks/pre-commit",
            "sub/.git/config",
            ".GIT/config",
            "a/../.git/x",
            "~/.config",
            "/home/u",
            "/",
        ];
        check(Risk::R5, Access::Write, &paths);
    }
}
