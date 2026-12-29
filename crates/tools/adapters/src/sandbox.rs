use std::ffi::{OsStr, OsString};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use nexus_tools_core::CommandBudget;

use crate::confine::{CONFINE, READ, WRITE};
use crate::protect::Protected;

const SYSTEMD_RUN: &str = "/usr/bin/systemd-run";
const CHOOM: &str = "/usr/bin/choom";
const PRLIMIT: &str = "/usr/bin/prlimit";
const BWRAP: &str = "/usr/bin/bwrap";

/// Se faltar memória, o sistema mata primeiro o comando, e não o modelo (500 no
/// `justfile`) nem o desktop.
const DIES_FIRST: &str = "900";

/// Onde o Nexus aparece dentro do sandbox, só para se restringir.
const LAUNCHER: &str = "/.nexus";

/// O que, dentro do `.git`, pode mandar executar um programa ou levar a outro
/// repositório.
const GIT_LOCKED: &[&str] = &[
    "config",
    "config.worktree",
    "hooks",
    "info",
    "modules",
    "worktrees",
    "objects/info",
];
pub(crate) const CREDENTIALS: &str = "/credentials";
const STAGE: &str = "/stage";

const POLL: Duration = Duration::from_millis(10);
/// Um programa que escreve mais do que isso é interrompido.
const MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Onde o Go pode estar. O primeiro que existir é usado.
const GO_ROOTS: &[(&str, &str)] = &[
    ("/usr/local/go", "/usr/local/go/bin"),
    ("/snap/go", "/snap/go/current/bin"),
    ("/usr/lib/go", "/usr/lib/go/bin"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxSettings {
    pub home: PathBuf,
    /// Dependências baixadas e resultados de compilação, só do Nexus: um
    /// projeto malicioso não alcança o `~/.cargo` do usuário.
    pub cache: PathBuf,
    /// Programa que chama [`crate::run_confined`]: o próprio Nexus.
    pub launcher: PathBuf,
    /// `XDG_RUNTIME_DIR`, por onde se fala com o systemd do usuário.
    pub runtime: PathBuf,
    /// Grupo do systemd com o teto de memória do Nexus inteiro.
    pub slice: String,
    pub timeout: Duration,
    pub memory_mb: u32,
    pub max_processes: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum SandboxError {
    #[error("não consegui preparar o sandbox: {0}")]
    Io(#[from] io::Error),
    #[error(
        "o sandbox não funciona nesta máquina (precisa de bubblewrap, systemd, Landlock e seccomp): {0}"
    )]
    Broken(String),
}

/// Executa programas isolados: `PROJETO.md`, seção 8.4.
pub struct Sandbox {
    settings: SandboxSettings,
    toolchain: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum End {
    /// `None` se um sinal matou o programa.
    Exited(Option<i32>),
    TimedOut,
    Cancelled,
    TooMuchOutput,
}

pub(crate) struct Finished {
    pub(crate) end: End,
    /// Saída e erros, na ordem em que foram escritos.
    pub(crate) output: Vec<u8>,
}

#[derive(Clone, Copy)]
pub(crate) struct Launch<'a> {
    pub(crate) root: &'a Path,
    pub(crate) protected: &'a Protected,
    pub(crate) program: &'a str,
    pub(crate) args: &'a [String],
    /// Só para baixar dependências, com aprovação.
    pub(crate) downloads: bool,
    /// Um servidor externo só lê o projeto: o que ele mudasse não daria para
    /// desfazer.
    pub(crate) read_only: bool,
    /// O que mais o programa pode ler, fora do projeto.
    pub(crate) extra: &'a [PathBuf],
    pub(crate) budget: CommandBudget,
    /// Só para as ferramentas de git do próprio Nexus.
    pub(crate) git: Option<GitAccess<'a>>,
}

impl Launch<'_> {
    const fn has_network(&self) -> bool {
        self.downloads || matches!(self.git, Some(GitAccess::Push { .. }))
    }
}

/// O que o git alcança. Em todos os casos o projeto é só para ler.
#[derive(Clone, Copy)]
pub(crate) enum GitAccess<'a> {
    Read,
    /// Monta o commit nesta pasta, fora do projeto.
    Stage(&'a Path),
    /// Grava no `.git`, menos em [`GIT_LOCKED`].
    Write,
    /// Envia pela internet, de um repositório vazio nesta pasta: nada da
    /// configuração do projeto vale.
    Push {
        stage: &'a Path,
        /// Chegam ao git por um cano, e viram um arquivo só dentro do sandbox. Nos
        /// argumentos ou no ambiente, outros programas as veriam.
        credentials: &'a [u8],
        /// `https`, ou `http` nos testes.
        protocol: &'a str,
    },
}

impl Sandbox {
    /// Executa um programa de teste: se o isolamento não funcionar aqui, é
    /// melhor saber já do que rodar sem ele.
    pub fn open(settings: SandboxSettings) -> Result<Self, SandboxError> {
        for dir in ["cargo/registry", "cargo/git", "go/mod", "go/build", "probe"] {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(settings.cache.join(dir))?;
        }
        File::create(settings.cache.join("empty"))?;
        copy_launcher(&settings)?;
        let toolchain = default_toolchain(&settings.home);
        let sandbox = Self {
            settings,
            toolchain,
        };
        let probe = Launch {
            root: &sandbox.settings.cache.join("probe"),
            protected: &Protected::default(),
            program: "true",
            args: &[],
            downloads: false,
            read_only: false,
            extra: &[],
            budget: CommandBudget {
                memory_mb: sandbox.settings.memory_mb,
                jobs: 1,
            },
            git: None,
        };
        let finished = sandbox.run(probe, Duration::from_secs(10), &|| false)?;
        if finished.end != End::Exited(Some(0)) {
            let reason = String::from_utf8_lossy(&finished.output);
            let reason: String = reason.trim().chars().take(300).collect();
            return Err(SandboxError::Broken(reason));
        }
        Ok(sandbox)
    }

    pub(crate) const fn settings(&self) -> &SandboxSettings {
        &self.settings
    }

    /// Volta só quando o programa e todos os filhos dele já morreram.
    pub(crate) fn run(
        &self,
        launch: Launch<'_>,
        time_left: Duration,
        is_cancelled: &dyn Fn() -> bool,
    ) -> io::Result<Finished> {
        if is_cancelled() {
            return Ok(Finished {
                end: End::Cancelled,
                output: Vec::new(),
            });
        }
        let deadline = Instant::now() + time_left.min(self.settings.timeout);
        let (mut reader, writer) = io::pipe()?;
        let input = match launch.git {
            Some(GitAccess::Push { credentials, .. }) => Some(credentials),
            _ => None,
        };
        let mut child = {
            let mut command = Command::new(SYSTEMD_RUN);
            command
                .args(self.arguments(launch))
                .env_clear()
                .env("XDG_RUNTIME_DIR", &self.settings.runtime)
                .stdin(input.map_or_else(Stdio::null, |_| Stdio::piped()))
                .stdout(writer.try_clone()?)
                .stderr(writer)
                // O Ctrl+C do terminal vai só para o Nexus, que encerra o programa.
                .process_group(0);
            // As pontas de escrita fecham aqui; sobram só as do programa.
            command.spawn()?
        };
        // Cabe no cano, então não trava. Se o programa já caiu, o resultado dele diz.
        if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
            let _ = stdin.write_all(input);
        }

        let flooded = Arc::new(AtomicBool::new(false));
        let signal = Arc::clone(&flooded);
        let collector = thread::spawn(move || collect(&mut reader, &signal));
        let end = wait(&mut child, deadline, is_cancelled, &flooded);
        if !matches!(end, Ok(End::Exited(_))) {
            // O `bwrap` leva junto tudo que estava no sandbox.
            let _ = child.kill();
            let _ = child.wait();
        }
        let output = collector
            .join()
            .map_err(|_| io::Error::other("output reader failed"))??;
        // O programa pode ter acabado antes de alguém ver o excesso.
        let end = match end? {
            End::Exited(_) if flooded.load(Ordering::Relaxed) => End::TooMuchOutput,
            end => end,
        };
        Ok(Finished { end, output })
    }

    /// Liga um programa que fica rodando, com as três saídas ligadas ao Nexus.
    /// Quem o recebe precisa encerrá-lo.
    pub(crate) fn start(&self, launch: Launch<'_>) -> io::Result<Child> {
        Command::new(SYSTEMD_RUN)
            .args(self.arguments(launch))
            .env_clear()
            .env("XDG_RUNTIME_DIR", &self.settings.runtime)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
    }

    /// Quatro camadas: grupo de recursos, limites do processo, isolamento e, já
    /// dentro dele, Landlock e seccomp.
    fn arguments(&self, launch: Launch<'_>) -> Vec<OsString> {
        let mut line = Line(Vec::new());
        line.add(["--user", "--scope", "--quiet", "--collect"]);
        line.add([format!("--slice={}", self.settings.slice)]);
        // Sem isto, o systemd gravaria os argumentos no diário do sistema.
        line.add(["--description=nexus command"]);
        let processors = thread::available_parallelism().map_or(1, std::num::NonZero::get);
        for property in [
            format!("MemoryMax={}M", launch.budget.memory_mb),
            "MemorySwapMax=0".to_owned(),
            format!("TasksMax={}", self.settings.max_processes),
            // Deixa um processador livre para o resto da máquina.
            format!("CPUQuota={}%", 100 * (processors - 1).max(1)),
            // Com `kill`, o desktop avisaria que a memória da máquina acabou, e só
            // acabou a do comando. O maior processo morre do mesmo jeito.
            "OOMPolicy=continue".to_owned(),
        ] {
            line.add(["-p", &property]);
        }
        line.add(["--", CHOOM, "-n", DIES_FIRST]);
        line.add(["--", PRLIMIT, "--core=0"]);
        line.add([format!("--fsize={MAX_FILE_BYTES}")]);
        line.add(["--", BWRAP]);
        line.add(["--unshare-user", "--unshare-ipc", "--unshare-pid"]);
        line.add(["--unshare-uts", "--unshare-cgroup"]);
        if !launch.has_network() {
            line.add(["--unshare-net"]);
        }
        line.add(["--disable-userns", "--assert-userns-disabled"]);
        line.add(["--cap-drop", "ALL"]);
        line.add(["--die-with-parent", "--new-session", "--clearenv"]);
        let visible = self.mounts(&mut line, launch);
        self.environment(&mut line, launch);
        // O Cargo lê a configuração da pasta onde roda, e ela pode mandar executar
        // um programa. Com rede, ele roda em uma pasta vazia, fora do projeto.
        let elsewhere = launch.downloads && launch.program == "cargo";
        let directory = if elsewhere {
            OsStr::new("/tmp")
        } else {
            launch.root.as_os_str()
        };
        line.add([OsStr::new("--chdir"), directory]);
        line.add(["--", LAUNCHER, CONFINE]);
        for (option, paths) in [(WRITE, &visible.write), (READ, &visible.read)] {
            for path in paths {
                line.add([OsStr::new(option), path.as_os_str()]);
            }
        }
        line.add(["--", launch.program]);
        line.add(launch.args);
        if elsewhere {
            line.add([
                OsStr::new("--manifest-path"),
                launch.root.join("Cargo.toml").as_os_str(),
            ]);
        }
        line.0
    }

    fn mounts(&self, line: &mut Line, launch: Launch<'_>) -> Visible {
        let mut visible = Visible {
            write: ["/dev", "/tmp"].map(PathBuf::from).into(),
            read: ["/usr", "/etc", "/proc"].map(PathBuf::from).into(),
        };
        line.bind("--ro-bind", &self.launcher(), Path::new(LAUNCHER));
        line.add(["--ro-bind", "/usr", "/usr"]);
        for dir in ["bin", "sbin", "lib", "lib64"] {
            line.add(["--symlink", &format!("usr/{dir}"), &format!("/{dir}")]);
        }
        line.add(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"]);
        let mut system = vec!["/etc/ld.so.cache", "/etc/alternatives", "/etc/localtime"];
        if launch.has_network() {
            system.extend([
                "/etc/ssl/certs",
                "/etc/resolv.conf",
                "/etc/hosts",
                "/etc/nsswitch.conf",
            ]);
        }
        for path in system {
            line.add(["--ro-bind-try", path, path]);
        }
        if let Some(root) = go().and_then(|(root, _)| outside_usr(Path::new(root))) {
            line.bind("--ro-bind", &root, &root);
            visible.read.push(root);
        }
        for dir in [".rustup", ".cargo/bin"] {
            let path = self.settings.home.join(dir);
            line.bind("--ro-bind-try", &path, &path);
            visible.read.push(path);
        }

        let cache = |dir: &str| self.settings.cache.join(dir);
        let (kind, list) = if launch.downloads {
            ("--bind", &mut visible.write)
        } else {
            ("--ro-bind", &mut visible.read)
        };
        for (dir, path) in [("cargo", "/cache/cargo"), ("go/mod", "/cache/go/mod")] {
            line.bind(kind, &cache(dir), Path::new(path));
            list.push(path.into());
        }
        for path in launch.extra {
            line.bind("--ro-bind", path, path);
            visible.read.push(path.clone());
        }
        let build = Path::new("/cache/go/build");
        let (kind, list) = if launch.read_only {
            ("--ro-bind", &mut visible.read)
        } else {
            ("--bind", &mut visible.write)
        };
        line.bind(kind, &cache("go/build"), build);
        list.extend([build.to_owned(), launch.root.to_owned()]);

        // O projeto vem depois, e as proteções dele por último: a última
        // montagem é a que vale.
        line.bind(kind, launch.root, launch.root);
        for path in &launch.protected.read_only {
            let path = launch.root.join(path);
            line.bind("--ro-bind", &path, &path);
        }
        for path in &launch.protected.hidden_files {
            line.bind("--ro-bind", &cache("empty"), &launch.root.join(path));
        }
        for path in &launch.protected.hidden_directories {
            let path = launch.root.join(path);
            line.add([OsStr::new("--tmpfs"), path.as_os_str()]);
        }
        match launch.git {
            None | Some(GitAccess::Read) => {}
            Some(GitAccess::Stage(directory)) => {
                line.bind("--bind", directory, Path::new(STAGE));
                visible.write.push(STAGE.into());
            }
            Some(GitAccess::Push { stage, .. }) => {
                line.bind("--bind", stage, Path::new(STAGE));
                visible.write.push(STAGE.into());
                line.add(["--perms", "0400", "--ro-bind-data", "0", CREDENTIALS]);
                visible.read.push(CREDENTIALS.into());
            }
            Some(GitAccess::Write) => {
                let git = launch.root.join(".git");
                line.bind("--bind", &git, &git);
                for name in GIT_LOCKED {
                    let path = git.join(name);
                    line.bind("--ro-bind-try", &path, &path);
                }
                visible.write.push(git);
            }
        }
        visible
    }

    fn launcher(&self) -> PathBuf {
        self.settings.cache.join(COPY)
    }

    fn environment(&self, line: &mut Line, launch: Launch<'_>) {
        let jobs = launch.budget.jobs.to_string();
        let home = |dir: &str| self.settings.home.join(dir).display().to_string();
        let go = go().map_or("/usr/bin", |(_, bin)| bin);
        let path = format!("{}:{go}:/usr/bin:/usr/local/bin", home(".cargo/bin"));
        let rustup = home(".rustup");
        let mut variables = vec![
            ("PATH", path.as_str()),
            ("HOME", "/tmp"),
            ("LANG", "C.UTF-8"),
            ("TERM", "dumb"),
            ("NO_COLOR", "1"),
            ("RUSTUP_HOME", &rustup),
            ("CARGO_HOME", "/cache/cargo"),
            ("CARGO_TERM_COLOR", "never"),
            ("CARGO_CARGO_NEW_VCS", "none"),
            ("CARGO_BUILD_JOBS", &jobs),
            ("GOMAXPROCS", "4"),
            ("GOMODCACHE", "/cache/go/mod"),
            ("GOCACHE", "/cache/go/build"),
            ("GOTOOLCHAIN", "local"),
            ("GOTELEMETRY", "off"),
            ("PYTHONDONTWRITEBYTECODE", "1"),
        ];
        if launch.downloads {
            // Com rede, nada que o projeto escolha pode executar.
            variables.extend([
                ("RUSTC", "rustc"),
                ("RUSTC_WRAPPER", ""),
                ("RUSTC_WORKSPACE_WRAPPER", ""),
                ("GOPROXY", "https://proxy.golang.org"),
            ]);
            if let Some(toolchain) = &self.toolchain {
                variables.push(("RUSTUP_TOOLCHAIN", toolchain));
            }
        } else {
            variables.extend([("CARGO_NET_OFFLINE", "true"), ("GOPROXY", "off")]);
        }
        let objects = launch.root.join(".git/objects").display().to_string();
        if let Some(access) = launch.git {
            variables.extend([
                ("GIT_CONFIG_NOSYSTEM", "1"),
                ("GIT_LITERAL_PATHSPECS", "1"),
                ("GIT_NO_LAZY_FETCH", "1"),
                ("GIT_OPTIONAL_LOCKS", "0"),
                ("GIT_TERMINAL_PROMPT", "0"),
            ]);
            if let GitAccess::Push { protocol, .. } = access {
                variables.extend([("GIT_DIR", STAGE), ("GIT_ALLOW_PROTOCOL", protocol)]);
            }
            if matches!(access, GitAccess::Stage(_) | GitAccess::Push { .. }) {
                variables.extend([
                    ("GIT_INDEX_FILE", "/stage/index"),
                    ("GIT_OBJECT_DIRECTORY", "/stage/objects"),
                    ("GIT_ALTERNATE_OBJECT_DIRECTORIES", &objects),
                ]);
            }
        }
        for (name, value) in variables {
            line.add(["--setenv", name, value]);
        }
    }
}

/// O que o Landlock libera. O resto fica proibido, mesmo se o `bwrap` falhar.
struct Visible {
    write: Vec<PathBuf>,
    read: Vec<PathBuf>,
}

struct Line(Vec<OsString>);

impl Line {
    fn add<T: Into<OsString>>(&mut self, arguments: impl IntoIterator<Item = T>) {
        self.0.extend(arguments.into_iter().map(Into::into));
    }

    fn bind(&mut self, kind: &str, from: &Path, to: &Path) {
        self.add([OsStr::new(kind), from.as_os_str(), to.as_os_str()]);
    }
}

const COPY: &str = "launcher";

/// Uma cópia, porque recompilar o Nexus com uma conversa aberta apaga o arquivo
/// que está em uso.
fn copy_launcher(settings: &SandboxSettings) -> io::Result<()> {
    let name = format!("{COPY}-{}.tmp", std::process::id());
    let temporary = settings.cache.join(name);
    let _ = fs::remove_file(&temporary);
    let mut options = OpenOptions::new();
    let mut to = options
        .write(true)
        .create_new(true)
        .mode(0o500)
        .open(&temporary)?;
    let copied = File::open(&settings.launcher).and_then(|mut from| io::copy(&mut from, &mut to));
    drop(to);
    copied
        .and_then(|_| fs::rename(&temporary, settings.cache.join(COPY)))
        .inspect_err(|_| {
            let _ = fs::remove_file(&temporary);
        })
}

fn go() -> Option<(&'static str, &'static str)> {
    GO_ROOTS
        .iter()
        .find(|(_, bin)| Path::new(bin).join("go").is_file())
        .copied()
}

/// `/usr` já está montado. Se o Go está nele, não há o que fazer; se é um link
/// para fora, falta o destino.
fn outside_usr(root: &Path) -> Option<PathBuf> {
    root.canonicalize()
        .ok()
        .filter(|real| !real.starts_with("/usr"))
}

/// O padrão do usuário, e não o que o projeto pede em `rust-toolchain.toml`.
fn default_toolchain(home: &Path) -> Option<String> {
    let text = fs::read_to_string(home.join(".rustup/settings.toml")).ok()?;
    text.lines()
        .find_map(|line| line.strip_prefix("default_toolchain = \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .map(str::to_owned)
}

fn wait(
    child: &mut Child,
    deadline: Instant,
    is_cancelled: &dyn Fn() -> bool,
    flooded: &AtomicBool,
) -> io::Result<End> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(End::Exited(status.code()));
        }
        if is_cancelled() {
            return Ok(End::Cancelled);
        }
        if flooded.load(Ordering::Relaxed) {
            return Ok(End::TooMuchOutput);
        }
        if Instant::now() >= deadline {
            return Ok(End::TimedOut);
        }
        thread::sleep(POLL);
    }
}

/// Continua lendo depois do limite, para o programa não travar escrevendo até
/// ser morto.
fn collect(reader: &mut impl Read, flooded: &AtomicBool) -> io::Result<Vec<u8>> {
    let mut output = Vec::new();
    let limit = u64::try_from(MAX_OUTPUT_BYTES).unwrap_or(u64::MAX);
    reader.by_ref().take(limit).read_to_end(&mut output)?;
    if reader.read(&mut [0])? > 0 {
        flooded.store(true, Ordering::Relaxed);
        io::copy(reader, &mut io::sink())?;
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_linked_go_is_mounted_where_it_really_is() {
        assert_eq!(outside_usr(Path::new("/usr/bin")), None);
        assert_eq!(outside_usr(Path::new("/bin")), None);
        assert_eq!(outside_usr(Path::new("/nao-existe")), None);
        let link = std::env::temp_dir().join(format!("nexus-go-{}", std::process::id()));
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink("/etc", &link).unwrap();
        assert_eq!(outside_usr(&link), Some(PathBuf::from("/etc")));
        fs::remove_file(link).unwrap();
    }
}
