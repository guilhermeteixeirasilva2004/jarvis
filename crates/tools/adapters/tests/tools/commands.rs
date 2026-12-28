//! Programas de verdade, no sandbox de verdade. Precisa de bubblewrap e
//! systemd; sem eles, estes testes falham em vez de serem pulados.

use std::fs::{self, File};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use jarvis_kernel::ErrorCode;
use jarvis_tools_adapters::{Sandbox, SandboxError, SandboxSettings};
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
print('home', sorted(set(os.listdir('{home}')) - {{'.cargo', '.rustup'}})[:3])
print('processos', len([p for p in os.listdir('/proc') if p.isdigit()]))
print('vazou', [k for k in os.environ if 'XDG' in k or 'DBUS' in k or 'SSH' in k or k == 'USER'])
"#
    );
    let text = project.python(&code).unwrap().text;
    assert!(!text.contains("ALCANCOU"), "{text}");
    assert!(text.contains("vazou []"), "{text}");
    // Da pasta pessoal só aparece o caminho até o projeto, se ele estiver nela.
    let first = project.root().strip_prefix(&home).ok().map(|path| {
        let first = path.components().next().unwrap();
        format!("home ['{}']", first.as_os_str().display())
    });
    assert!(
        text.contains(&first.unwrap_or_else(|| "home []".to_owned())),
        "{text}"
    );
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
    assert_eq!(failure.output.text, "antes\n");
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
    assert_eq!(project.python(SURVIVOR).unwrap().text, "antes\n");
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
    let push = json!({"program": "git", "args": ["push"]});
    let (code, message) = project.call("run_command", &push).unwrap_err();
    assert_eq!(code, ErrorCode::Unavailable);
    assert!(message.contains("cargo fetch"));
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
    assert!(journal.contains("jarvis command"));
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
fn a_machine_without_a_working_sandbox_is_refused() {
    let project = Project::new("cmd_broken");
    let settings = SandboxSettings {
        home: "/nao-existe".into(),
        cache: project.snapshots().join("cache"),
        runtime: "/nao-existe".into(),
        timeout: LONG,
        memory_mb: 512,
        max_processes: 64,
    };
    assert!(matches!(
        Sandbox::open(settings),
        Err(SandboxError::Broken(_))
    ));
}
