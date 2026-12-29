//! Risco de executar um programa. O que ele faz por dentro só o sandbox segura;
//! aqui se decide o que dá para ver nos argumentos.

use nexus_kernel::Risk;

use crate::{Rules, paths};

/// Proibidos mesmo que alguém os ponha na lista permitida: dão privilégio,
/// controlam outra máquina ou contêiner, ou só servem para esconder outro
/// comando.
const FORBIDDEN: &[&str] = &[
    "bash",
    "busybox",
    "dash",
    "doas",
    "docker",
    "env",
    "fish",
    "ksh",
    "lxc",
    "lxd",
    "nc",
    "ncat",
    "nohup",
    "pkexec",
    "podman",
    "scp",
    "setsid",
    "sftp",
    "sh",
    "socat",
    "ssh",
    "su",
    "sudo",
    "systemctl",
    "systemd-run",
    "xargs",
    "zsh",
];

const CARGO_LOCAL: &[&str] = &[
    "b", "bench", "build", "c", "check", "clean", "clippy", "d", "doc", "fmt", "init", "metadata",
    "new", "nextest", "r", "run", "t", "test", "tree", "version",
];
const CARGO_NETWORK: &[&str] = &[
    "add",
    "fetch",
    "generate-lockfile",
    "install",
    "search",
    "update",
    "vendor",
];
const CARGO_PUBLISH: &[&str] = &["owner", "publish", "yank"];

const GO_LOCAL: &[&str] = &[
    "build", "clean", "doc", "env", "fmt", "generate", "list", "run", "test", "tool", "version",
    "vet",
];
const GO_NETWORK: &[&str] = &["get", "install", "work"];

const GIT_READ: &[&str] = &[
    "blame",
    "describe",
    "diff",
    "grep",
    "log",
    "ls-files",
    "rev-parse",
    "shortlog",
    "show",
    "status",
];
const GIT_NETWORK: &[&str] = &["clone", "fetch", "ls-remote", "pull", "remote", "submodule"];

/// Nenhuma configuração libera estes.
#[must_use]
pub fn is_forbidden(program: &str) -> bool {
    FORBIDDEN.contains(&program)
}

pub(crate) fn classify(rules: &Rules, program: &str, args: &[String]) -> Risk {
    // Com `/` no nome, um arquivo do projeto poderia se passar pelo programa.
    let known = rules.allowed_programs.iter().any(|name| name == program)
        && !program.contains('/')
        && !is_forbidden(program);
    if !known
        || args
            .iter()
            .any(|arg| arg.contains('\0') || paths::reaches_forbidden(rules, arg))
    {
        return Risk::R5;
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let by_command = match program {
        "cargo" => cargo(&args),
        "go" => go(&args),
        "git" => git(&args),
        "python3" => python(&args),
        // Inclui o `node`: sem rede e sem o `npm`, ele não instala nada.
        _ => Risk::R2,
    };
    let by_paths = if args.iter().any(|arg| paths::leaves_workspace(rules, arg)) {
        Risk::R3
    } else {
        Risk::R2
    };
    by_command.max(by_paths)
}

fn cargo(args: &[&str]) -> Risk {
    // `cargo +nightly build`: a versão pode ser baixada na hora.
    let (toolchain, args) = match args {
        [first, rest @ ..] if first.starts_with('+') => (Risk::R3, rest),
        _ => (Risk::R2, args),
    };
    let command = match args {
        ["--version" | "-V" | "--help" | "-h" | "--list", ..] => Risk::R2,
        [name, ..] if CARGO_LOCAL.contains(name) => Risk::R2,
        [name, ..] if CARGO_NETWORK.contains(name) => Risk::R3,
        [name, ..] if CARGO_PUBLISH.contains(name) => Risk::R4,
        // Inclui `login` e comandos de terceiros, como `cargo-qualquer`.
        _ => Risk::R5,
    };
    command.max(toolchain)
}

fn go(args: &[&str]) -> Risk {
    match args {
        ["mod", "download" | "tidy" | "vendor" | "why", ..] => Risk::R3,
        ["mod", ..] => Risk::R2,
        [name, ..] if GO_LOCAL.contains(name) => Risk::R2,
        [name, ..] if GO_NETWORK.contains(name) => Risk::R3,
        _ => Risk::R5,
    }
}

fn git(args: &[&str]) -> Risk {
    match args {
        ["--version", ..] => Risk::R2,
        // Opção antes do comando, como `-c alias.x=!cmd`, pode executar
        // qualquer coisa.
        [] => Risk::R5,
        [name, ..] if name.starts_with('-') => Risk::R5,
        [name, ..] if GIT_READ.contains(name) => Risk::R2,
        [name, ..] if GIT_NETWORK.contains(name) => Risk::R3,
        // `push`, `clean`, `reset`, `checkout` e qualquer outro que grave.
        _ => Risk::R4,
    }
}

fn python(args: &[&str]) -> Risk {
    let installs = args.iter().any(|arg| {
        let module = arg.strip_prefix("-m").unwrap_or(arg);
        ["pip", "ensurepip", "venv"].contains(&module)
    });
    if installs { Risk::R3 } else { Risk::R2 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn risk(command: &str) -> Risk {
        let rules = Rules {
            workspace: "/home/u/proj".to_owned(),
            home: "/home/u".to_owned(),
            server_tools: std::collections::BTreeMap::new(),
            allowed_programs: [
                "cargo", "rustc", "go", "python3", "node", "git", "sudo", "sh", "./x",
            ]
            .map(str::to_owned)
            .to_vec(),
        };
        let mut words = command.split(' ').map(str::to_owned);
        let program = words.next().unwrap();
        classify(&rules, &program, &words.collect::<Vec<_>>())
    }

    fn check(expected: Risk, commands: &[&str]) {
        for command in commands {
            assert_eq!(risk(command), expected, "{command}");
        }
    }

    #[test]
    fn everyday_commands_run() {
        check(
            Risk::R2,
            &[
                "cargo test",
                "cargo build --release",
                "cargo clippy -- -D warnings",
                "cargo --version",
                "rustc src/main.rs",
                "go test ./...",
                "go mod init x",
                "python3 script.py --json",
                "node --test",
                "node --check script.js",
                "git status",
                "git diff --stat",
                "cargo run -- --out=/home/u/proj/x",
            ],
        );
    }

    #[test]
    fn network_and_outside_paths_ask() {
        check(
            Risk::R3,
            &[
                "cargo add serde",
                "cargo fetch",
                "cargo +nightly test",
                "go get x",
                "go mod tidy",
                "git pull",
                "python3 -m pip install x",
                "python3 -mpip install x",
                "cargo test --manifest-path=../outro/Cargo.toml",
                "python3 /tmp/x.py",
                "node /tmp/x.js",
                "python3 -c open('/etc/hostname')",
                "rustc ~/x.rs",
            ],
        );
    }

    #[test]
    fn publishing_and_discarding_always_ask() {
        check(
            Risk::R4,
            &[
                "cargo publish",
                "git push",
                "git clean -fdx",
                "git reset --hard",
                "git checkout .",
                "git commit -m x",
                "cargo +nightly publish",
            ],
        );
    }

    #[test]
    fn everything_else_is_forbidden() {
        check(
            Risk::R5,
            &[
                "rm -rf .",
                "cat README.md",
                "sudo ls",
                "sh -c ls",
                "./cargo test",
                "/usr/bin/cargo test",
                "cargo login",
                "cargo qualquer",
                "cargo",
                "go",
                "git",
                "git -c alias.x=!sh x",
                "cargo --config x test",
                "python3 ~/.ssh/id_rsa",
                "node ~/.ssh/id_rsa",
                "npm install x",
                "python3 -c open('/home/u/.ssh/id_rsa')",
                "rustc --cfg=/proc/self/environ",
                "git diff --no-index a ../.config/nexus/config.toml",
                "python3 a\0b",
                "./x",
                "",
            ],
        );
    }
}
