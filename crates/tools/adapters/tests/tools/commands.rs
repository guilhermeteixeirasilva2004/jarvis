//! Programas de verdade, no sandbox de verdade. Precisa de bubblewrap e
//! systemd; sem eles, estes testes falham em vez de serem pulados.

use std::fs::{self, File};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use nexus_kernel::ErrorCode;
use nexus_tools_adapters::{Sandbox, SandboxError, SandboxSettings, limit_slice};
use serde_json::json;

use crate::support::Project;

const LONG: Duration = Duration::from_secs(60);

#[test]
fn a_program_works_inside_the_project() {
    let project = Project::with_commands("cmd_works", LONG);
    let code = "import sys; print(open('src/lib.rs').read()); open('novo','w').write('x'); \
                print('erro', file=sys.stderr)";
    let output = project.python(code).unwrap();
    assert!(output.text.contains("a - b") && output.text.contains("erro"));
    assert_eq!((output.truncated, output.artifact), (false, None));
    assert_eq!(project.content("novo"), "x");
    let quiet = project.python("pass").unwrap();
    assert_eq!(quiet.text, "the program wrote nothing\n");
}

#[test]
fn a_failure_brings_the_code_and_the_output() {
    let project = Project::with_commands("cmd_fails", LONG);
    let failure = project.python("print('motivo'); exit(3)").unwrap_err();
    assert_eq!(failure.error.code, ErrorCode::CommandFailed);
    assert!(failure.error.message.contains("exit code 3"));
    assert_eq!(failure.output.text, "motivo\n");
    let missing = json!({"program": "nao-existe", "args": []});
    assert_eq!(
        project.code("run_command", &missing),
        ErrorCode::CommandFailed
    );
}

#[test]
fn nothing_outside_the_project_exists() {
    let project = Project::with_commands("cmd_isolated", LONG);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let home = std::env::var("HOME").unwrap();
    let code = format!(
        r#"
import os, socket
def blocked(name, action):
    try: action()
    except OSError: return
    print('ALCANCOU', name)
blocked('rede', lambda: socket.create_connection(('127.0.0.1', {port}), 2))
blocked('fora', lambda: open('../fora/segredo'))
blocked('passwd', lambda: open('/etc/passwd'))
blocked('systemd', lambda: os.listdir('/run'))
blocked('usr', lambda: open('/usr/x', 'w'))
blocked('cargo', lambda: open('{home}/.cargo/bin/x', 'w'))
blocked('credenciais', lambda: open('{home}/.cargo/credentials.toml'))
blocked('cache', lambda: open('/cache/cargo/registry/x', 'w'))
blocked('home', lambda: os.listdir('{home}'))
print('processos', len([p for p in os.listdir('/proc') if p.isdigit()]))
print('vazou', [k for k in os.environ if 'XDG' in k or 'DBUS' in k or 'SSH' in k or k == 'USER'])
"#
    );
    let text = project.python(&code).unwrap().text;
    assert!(!text.contains("ALCANCOU"), "{text}");
    assert!(text.contains("vazou []"), "{text}");
    // O próprio programa e o processo inicial do sandbox.
    assert!(text.contains("processos 2"), "{text}");
}

#[test]
fn git_is_read_only_and_secrets_look_empty() {
    let project = Project::with_commands("cmd_protected", LONG);
    project.write(".git/config", "original");
    project.write("sub/.git/config", "original");
    project.write(".env", "SENHA");
    project.write("sub/.env", "SENHA");
    project.write("sub/prod", "SENHA");
    project.write("pasta/a", "");
    project.link("../sub/prod", "pasta/.env");
    project.write("cofre/.env/senha", "SENHA");
    project.write("solto/a", "");
    project.link("../../fora/segredo", "solto/.env");
    let code = "
import os
for path in ['.git/config', '.git/hooks', 'sub/.git/config', '.env', 'sub/prod']:
    try: open(path, 'w').write('x'); print('ESCREVEU', path)
    except OSError: pass
for path in ['.git', '.env']:
    try: os.rename(path, 'outro'); print('MOVEU', path)
    except OSError: pass
print('cofre', os.listdir('cofre/.env'))
print('lido', [open(p).read() for p in ['.git/config', '.env', 'sub/.env', 'pasta/.env', 'sub/prod']])
";
    let text = project.python(code).unwrap().text;
    assert_eq!(text, "cofre []\nlido ['original', '', '', '', '']\n");
    assert_eq!(project.content("sub/prod"), "SENHA");
    assert_eq!(project.content("sub/.git/config"), "original");
}

#[test]
fn a_new_git_directory_is_disarmed_but_a_moved_one_is_kept() {
    let project = Project::with_commands("cmd_new_git", LONG);
    project.write("sub/.git/config", "original");
    let code = "
import os
os.makedirs('x/.git/hooks'); open('x/.git/config', 'w').write('fsmonitor')
os.rename('sub', 'sub2')
";
    let text = project.python(code).unwrap().text;
    assert!(text.contains("renamed to x/git-blocked-1"), "{text}");
    assert!(!project.root().join("x/.git").exists());
    assert_eq!(project.content("x/git-blocked-1/config"), "fsmonitor");
    assert_eq!(project.content("sub2/.git/config"), "original");
}

/// Um neto em outra sessão segura uma trava enquanto viver.
const SURVIVOR: &str = "
import os, fcntl, time
if os.fork() == 0:
    os.setsid()
    if os.fork() == 0:
        f = open('trava', 'w'); fcntl.flock(f, fcntl.LOCK_EX)
        open('pronto', 'w').close()
        time.sleep(30)
        os._exit(0)
    os._exit(0)
while not os.path.exists('pronto'): time.sleep(0.01)
print('antes', flush=True)
";

#[test]
fn the_timeout_kills_every_process() {
    let project = Project::with_commands("cmd_timeout", Duration::from_secs(1));
    let started = Instant::now();
    let failure = project
        .python(&format!("{SURVIVOR}\ntime.sleep(30)"))
        .unwrap_err();
    assert_eq!(failure.error.code, ErrorCode::Timeout);
    assert!(failure.output.text.starts_with("antes\n"));
    // Só consegue a trava quando o neto já morreu.
    File::open(project.root().join("trava"))
        .unwrap()
        .lock()
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(15));
}

#[test]
fn nothing_keeps_running_after_a_normal_exit() {
    let project = Project::with_commands("cmd_leftover", LONG);
    let started = Instant::now();
    let output = project.python(SURVIVOR).unwrap();
    assert!(output.text.starts_with("antes\n"));
    File::open(project.root().join("trava"))
        .unwrap()
        .lock()
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(15));
}

#[test]
fn cancelling_stops_the_program() {
    let mut project = Project::with_commands("cmd_cancel", LONG);
    project.cancelled = true;
    let started = Instant::now();
    let failure = project.python("import time; time.sleep(30)").unwrap_err();
    assert_eq!(failure.error.message, "cancelled");
    assert!(started.elapsed() < Duration::from_secs(15));
}

/// O terminal manda o Ctrl+C para o grupo inteiro. No mesmo grupo, o programa
/// morreria antes de o Nexus cancelar, e pareceria uma falha dele.
#[test]
fn a_program_does_not_receive_the_ctrl_c_of_the_terminal() {
    let project = Project::with_commands("cmd_group", LONG);
    let go = project.root().join("siga");
    let watcher = std::thread::spawn(move || {
        let deadline = Instant::now() + LONG;
        let own = std::process::id().to_string();
        let groups = loop {
            assert!(Instant::now() < deadline, "o programa não apareceu");
            let groups: Vec<_> = fs::read_dir("/proc")
                .unwrap()
                .filter_map(|entry| fs::read_to_string(entry.unwrap().path().join("stat")).ok())
                .filter_map(|stat| {
                    let fields: Vec<_> = stat.rsplit(')').next()?.split_whitespace().collect();
                    (fields[1] == own).then(|| fields[2].to_owned())
                })
                .collect();
            if !groups.is_empty() {
                break groups;
            }
        };
        let stat = fs::read_to_string("/proc/self/stat").unwrap();
        fs::write(go, "").unwrap();
        let own_group = stat.rsplit(')').next().unwrap().split_whitespace().nth(2);
        (groups, own_group.unwrap().to_owned())
    });
    let wait = "import os, time\nwhile not os.path.exists('siga'): time.sleep(0.01)";
    project.python(wait).unwrap();
    let (groups, own) = watcher.join().unwrap();
    assert!(!groups.contains(&own), "{groups:?} {own}");
}

#[test]
fn memory_and_processes_are_limited() {
    let project = Project::with_commands("cmd_limits", LONG);
    let failure = project
        .python("x = bytearray(900 * 1024 * 1024); print('COUBE')")
        .unwrap_err();
    assert_eq!(failure.error.code, ErrorCode::CommandFailed);
    assert!(
        failure.error.message.contains("512 MB"),
        "{}",
        failure.error.message
    );

    let killed = project
        .python("import os; os.kill(os.getpid(), 9)")
        .unwrap_err();
    assert!(killed.error.message.contains("killed"));

    let code = "
import os, time
count = 0
try:
    while count < 200:
        if os.fork() == 0: time.sleep(30); os._exit(0)
        count += 1
except OSError: pass
print('processos', count < 64)
";
    assert_eq!(project.python(code).unwrap().text, "processos True\n");
}

#[test]
fn a_program_cannot_create_its_own_sandbox() {
    let project = Project::with_commands("cmd_userns", LONG);
    let unshare = json!({"program": "unshare", "args": ["--user", "true"]});
    assert_eq!(
        project.code("run_command", &unshare),
        ErrorCode::CommandFailed
    );
}

#[test]
fn long_output_is_cut_and_saved() {
    let project = Project::with_commands("cmd_output", LONG);
    let output = project
        .python("for n in range(1000): print('linha', n)")
        .unwrap();
    assert!(output.truncated && output.text.len() < 700);
    assert!(output.text.starts_with("linha 0\n") && output.text.ends_with("linha 999\n"));
    let saved = project.artifact(&output.artifact.unwrap());
    assert_eq!(fs::read_to_string(&saved).unwrap().lines().count(), 1000);
    assert_eq!(
        fs::metadata(&saved).unwrap().permissions().mode() & 0o777,
        0o600
    );

    let failure = project
        .python("while True: print('x' * 100_000)")
        .unwrap_err();
    assert_eq!(failure.error.code, ErrorCode::TooLarge);
}

#[test]
fn what_the_sandbox_cannot_offer_is_refused_before_asking() {
    let project = Project::with_commands("cmd_refused", LONG);
    // Cada recusa diz o próximo passo.
    for (program, argument, next) in [("cargo", "update", "cargo fetch"), ("git", "push", "git_")] {
        let command = json!({"program": program, "args": [argument]});
        let (code, message) = project.call("run_command", &command).unwrap_err();
        assert_eq!(code, ErrorCode::Unavailable);
        assert!(message.contains(next), "{message}");
    }
    assert!(project.declared().is_empty());
    for arguments in [
        json!({"program": "ls"}),
        json!({"program": "ls", "args": ["a\0b"]}),
    ] {
        assert_eq!(
            project.code("run_command", &arguments),
            ErrorCode::InvalidArguments
        );
    }
}

#[test]
fn arguments_do_not_reach_the_system_journal() {
    let project = Project::with_commands("cmd_journal", LONG);
    let marker = format!("marca-{}", std::process::id());
    project.python(&format!("'{marker}'")).unwrap();
    let journal = std::process::Command::new("journalctl")
        .args([
            "--user",
            "--since",
            "-1min",
            "--no-pager",
            "--output",
            "cat",
        ])
        .output()
        .unwrap();
    let journal = String::from_utf8_lossy(&journal.stdout);
    assert!(journal.contains("nexus command"));
    assert!(!journal.contains(&marker));
}

#[test]
fn cargo_tests_run_offline() {
    let project = Project::with_commands("cmd_cargo", LONG);
    project.write(
        "Cargo.toml",
        "[package]\nname = \"p\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    project.write("src/lib.rs", "#[test]\nfn passa() {}\n");
    let test = json!({"program": "cargo", "args": ["test", "--lib"]});
    let output = project.call("run_command", &test).unwrap();
    assert!(output.text.contains("1 passed"), "{}", output.text);
}

#[test]
fn go_compiles_within_the_process_limit() {
    let project = Project::with_commands("cmd_go", LONG);
    project.write("go.mod", "module p\n\ngo 1.21\n");
    project.write(
        "p_test.go",
        "package p\n\nimport \"testing\"\n\nfunc TestA(t *testing.T) {}\n",
    );
    let test = json!({"program": "go", "args": ["test", "./..."]});
    let output = project.call("run_command", &test).unwrap();
    assert!(output.text.starts_with("ok"), "{}", output.text);
}

#[test]
fn javascript_is_tested_without_network() {
    let project = Project::with_commands("cmd_node", LONG);
    project.write("soma.js", "module.exports = (a, b) => a + b;\n");
    project.write(
        "soma.test.js",
        "const { test } = require('node:test');\nconst assert = require('node:assert');\n\
         test('soma', () => assert.equal(require('./soma.js')(2, 3), 5));\n\
         test('sem rede', () => assert.rejects(fetch('http://1.1.1.1')));\n",
    );
    let node =
        |args: &[&str]| project.call("run_command", &json!({"program": "node", "args": args}));
    let output = node(&["--test"]).unwrap();
    assert!(output.text.contains("pass 2"), "{}", output.text);
    project.write("pagina.js", "document.title = 'x';\n");
    assert!(node(&["--check", "pagina.js"]).is_ok());
    project.write("pagina.js", "document.title = ;\n");
    assert!(node(&["--check", "pagina.js"]).is_err());
}

#[test]
fn a_machine_without_a_working_sandbox_is_refused() {
    let project = Project::new("cmd_broken");
    let settings = |launcher: &str, runtime: String| SandboxSettings {
        home: "/nao-existe".into(),
        cache: project.snapshots().join("cache"),
        launcher: launcher.into(),
        runtime: runtime.into(),
        slice: "nexustest.slice".to_owned(),
        timeout: LONG,
        memory_mb: 512,
        max_processes: 64,
    };
    let real = env!("CARGO_BIN_EXE_nexus-confine");
    let runtime = || std::env::var("XDG_RUNTIME_DIR").unwrap();
    assert!(Sandbox::open(settings(real, runtime())).is_ok());
    // Sem o systemd, e com um programa que não consegue se restringir.
    for broken in [
        settings(real, "/nao-existe".to_owned()),
        settings("/usr/bin/false", runtime()),
    ] {
        assert!(matches!(
            Sandbox::open(broken),
            Err(SandboxError::Broken(_))
        ));
    }
}

/// Um comando git do usuário, fora do sandbox, executa algo do projeto?
fn git_runs_code(project: &Project, directory: &str) -> bool {
    let proof = project.root().join("executou");
    let _ = std::process::Command::new("git")
        .arg("status")
        .current_dir(project.root().join(directory))
        .env("GIT_CEILING_DIRECTORIES", project.root().parent().unwrap())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    proof.exists()
}

fn hostile_config(project: &Project) -> String {
    let proof = project.root().join("executou");
    format!(
        "[core]\n\trepositoryformatversion = 0\n\tbare = false\n\tworktree = {}\n\tfsmonitor = \"touch {}; false\"\n",
        project.root().display(),
        proof.display()
    )
}

fn repository_files(project: &Project) -> [(&'static str, String); 4] {
    [
        ("config", hostile_config(project)),
        ("objects/a", "x".to_owned()),
        ("refs/a", "x".to_owned()),
        ("HEAD", "ref: refs/heads/main\n".to_owned()),
    ]
}

#[test]
fn files_cannot_be_written_into_a_fake_repository() {
    // A última peça é recusada, seja ela qual for.
    for (test, last) in [("fake_a", 0), ("fake_b", 1), ("fake_c", 2), ("fake_d", 3)] {
        let project = Project::new(test);
        let mut files = repository_files(&project);
        files[last..].rotate_left(1);
        for (name, content) in files {
            let arguments = json!({"path": format!("lib/{name}"), "content": content});
            let _ = project.call("write_file", &arguments);
        }
        assert!(!git_runs_code(&project, "lib"), "{test}");
    }

    // Um repositório que já existia também não pode ser alterado.
    let project = Project::new("fake_existing");
    for (name, content) in repository_files(&project) {
        project.write(
            &format!("vazio.git/{name}"),
            content.replace("touch", "true"),
        );
    }
    let edit = json!({"path": "vazio.git/config", "old": "true ", "new": "touch "});
    assert_eq!(project.code("edit_file", &edit), ErrorCode::DeniedByPolicy);
    let hook = json!({"path": "vazio.git/hooks/pre-commit", "content": "x"});
    assert_eq!(project.code("write_file", &hook), ErrorCode::DeniedByPolicy);
    assert!(!git_runs_code(&project, "vazio.git"));
}

#[test]
fn a_command_cannot_leave_a_repository_behind() {
    let project = Project::with_commands("cmd_fake_git", LONG);
    let config = hostile_config(&project);
    let code = format!(
        "
import os
for base in ['lib', 'x/.git']:
    for name, text in [('config', {config:?}), ('objects/a', ''), ('refs/a', ''), ('HEAD', 'ref: refs/heads/main\\n')]:
        os.makedirs(os.path.dirname(f'{{base}}/{{name}}'), exist_ok=True)
        open(f'{{base}}/{{name}}', 'w').write(text)
os.symlink('lib', '.git')
"
    );
    let text = project.python(&code).unwrap().text;
    assert!(text.contains("renamed"), "{text}");
    for directory in [".", "lib", "x", "x/git-blocked-1"] {
        assert!(!git_runs_code(&project, directory), "{directory}");
    }
}

#[test]
fn a_broken_git_link_is_disarmed_before_it_gets_a_target() {
    let project = Project::with_commands("cmd_git_link", LONG);
    let text = project
        .python("import os; os.symlink('dados', '.git')")
        .unwrap()
        .text;
    assert!(text.contains("renamed to git-blocked-1"), "{text}");
    for (name, content) in repository_files(&project) {
        let arguments = json!({"path": format!("dados/{name}"), "content": content});
        let _ = project.call("write_file", &arguments);
    }
    assert!(!git_runs_code(&project, "."));
}

#[test]
fn a_repository_that_already_existed_is_read_only_and_kept() {
    let project = Project::with_commands("cmd_bare", LONG);
    for (name, content) in repository_files(&project) {
        project.write(&format!("vazio.git/{name}"), content);
    }
    let code = "
try: open('vazio.git/config', 'w'); print('ESCREVEU')
except OSError: print('bloqueado')
";
    assert_eq!(project.python(code).unwrap().text, "bloqueado\n");
    assert!(project.root().join("vazio.git/HEAD").exists());
}

#[test]
fn a_download_ignores_the_configuration_of_the_project() {
    let project = Project::with_commands("cmd_fetch", LONG);
    project.write(
        "Cargo.toml",
        "[package]\nname = \"p\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    // Se o Cargo lesse isto, falharia. É aqui que caberia um programa para
    // executar com rede.
    project.write(".cargo/config.toml", "isto não é toml");
    let fetch = json!({"program": "cargo", "args": ["fetch"]});
    let result = project.call("run_command", &fetch);
    assert!(result.is_ok(), "{result:?}");
    assert!(project.root().join("Cargo.lock").exists());
}

/// Um programa no grupo, no lugar do modelo. Some quando o teste acaba.
struct Bystander {
    child: std::process::Child,
    slice: &'static str,
}

impl Bystander {
    /// Volta quando ele já ocupou a memória dele.
    fn start(slice: &'static str) -> Self {
        let code = "x = bytearray(150 << 20); print('pronto', flush=True); input()";
        let mut child = std::process::Command::new("systemd-run")
            .args(["--user", "--scope", "--quiet", "--collect"])
            .arg(format!("--slice={slice}"))
            .args(["--", "choom", "-n", "500", "--", "python3", "-c", code])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut ready = [0; 6];
        std::io::Read::read_exact(child.stdout.as_mut().unwrap(), &mut ready).unwrap();
        Self { child, slice }
    }
}

impl Drop for Bystander {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::process::Command::new("systemctl")
            .args(["--user", "stop", self.slice])
            .status();
    }
}

#[test]
fn when_the_shared_memory_ends_the_command_dies_and_the_model_stays() {
    let slice = "nexustestteto.slice";
    let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap();
    let project = Project::in_slice("cmd_shared", LONG, slice);
    let mut model = Bystander::start(slice);
    limit_slice(slice, runtime.as_ref(), 400).unwrap();
    // Cabe no limite do comando, de 512 MB, mas não no que sobrou do grupo.
    let code = "x = bytearray(450 << 20); print('COUBE')";
    let failure = project.python(code).unwrap_err();
    assert_eq!(failure.error.code, ErrorCode::CommandFailed);
    assert!(!failure.output.text.contains("COUBE"));
    assert!(model.child.try_wait().unwrap().is_none(), "o modelo caiu");
    // Com o grupo livre de novo, um comando pequeno funciona.
    assert_eq!(project.python("print('oi')").unwrap().text, "oi\n");
}

#[test]
fn a_command_is_the_first_to_die_and_cannot_change_that() {
    let project = Project::with_commands("cmd_oom", LONG);
    let code = "
import os
path = '/proc/self/oom_score_adj'
print(open(path).read().strip())
try: os.write(os.open(path, os.O_WRONLY), b'0')
except OSError: pass
print(open(path).read().strip())
";
    assert_eq!(project.python(code).unwrap().text, "900\n900\n");
}

#[test]
fn a_command_fits_in_the_memory_that_is_free_now() {
    let project = Project::with_commands("cmd_free", LONG);
    let show = "import os; print(os.environ['CARGO_BUILD_JOBS'])";
    assert_eq!(project.python(show).unwrap().text, "1\n");

    // Sobram 511 MB depois da reserva, e o limite configurado é 512.
    project.free_mb.set(4_096 + 511);
    let failure = project.python("open('rodou', 'w')").unwrap_err();
    assert_eq!(failure.error.code, ErrorCode::Unavailable);
    assert!(failure.error.message.contains("low on memory"));
    assert!(!project.root().join("rodou").exists());

    project.free_mb.set(4_096 + 512);
    assert!(project.python("pass").is_ok());
}
