//! Landlock e seccomp. Alguns testes não usam o `bwrap`, para provar que as duas
//! barreiras seguram sozinhas.

use std::collections::BTreeSet;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixListener};
use std::path::Path;
use std::process::{Command, Output};
use std::time::Duration;

use nexus_tools_adapters::CONFINE;

use crate::support::Project;

const LONG: Duration = Duration::from_secs(60);

/// Só com as duas barreiras: escreve no projeto e lê `/usr`.
fn confined(project: &Project, code: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_nexus-confine"))
        .args([
            CONFINE,
            "--read",
            "/usr",
            "--read",
            "/nao-existe",
            "--write",
        ])
        .arg(project.root())
        .args(["--", "/usr/bin/python3", "-c", code])
        .current_dir(project.root())
        .output()
        .unwrap()
}

/// `blocked` mostra o que não devolveu exatamente o erro esperado.
const HELPERS: &str = r"
import ctypes, errno, os, socket
libc = ctypes.CDLL(None, use_errno=True)
def call(number, *args):
    if libc.syscall(ctypes.c_long(number), *map(ctypes.c_long, args)) < 0:
        raise OSError(ctypes.get_errno(), 'x')
def blocked(name, expected, action):
    try: action()
    except OSError as error:
        if error.errno != expected: print('OUTRO ERRO', name, errno.errorcode[error.errno])
    else: print('PASSOU', name)
";

#[test]
fn a_single_file_can_be_released_without_its_neighbors() {
    let project = Project::new("confine_one_file");
    project.write("um", "UM");
    project.write("dois", "DOIS");
    let code = format!(
        "{HELPERS}\nprint(open('um').read())\nblocked('vizinho', errno.EACCES, lambda: open('dois'))"
    );
    let output = Command::new(env!("CARGO_BIN_EXE_nexus-confine"))
        .args([CONFINE, "--read", "/usr", "--read"])
        .arg(project.root().join("um"))
        .args(["--", "/usr/bin/python3", "-c", &code])
        .current_dir(project.root())
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "UM\n",
        "{output:?}"
    );
}

#[test]
fn landlock_holds_without_the_other_layers() {
    let project = Project::new("confine_files");
    let outside = project.root().join("../fora/segredo");
    let name = format!("nexus-test-{}", std::process::id());
    let address = SocketAddr::from_abstract_name(&name).unwrap();
    let _listener = UnixListener::bind_addr(&address).unwrap();
    let code = format!(
        r"{HELPERS}
open('novo', 'w').write('x'); os.mkdir('pasta'); os.rename('novo', 'pasta/novo')
os.symlink('{outside}', 'atalho')
E = errno.EACCES
blocked('ler fora', E, lambda: open('{outside}'))
blocked('ler por link', E, lambda: open('atalho'))
blocked('escrever fora', E, lambda: open('{outside}', 'a'))
blocked('criar fora', E, lambda: open('../fora/novo', 'w'))
blocked('apagar fora', E, lambda: os.remove('{outside}'))
blocked('truncar fora', E, lambda: os.truncate('{outside}', 0))
blocked('listar fora', E, lambda: os.listdir('../fora'))
blocked('mover para fora', E, lambda: os.rename('pasta/novo', '../fora/novo'))
blocked('executar fora', E, lambda: os.execv('{binary}', ['x']))
blocked('ler etc', E, lambda: open('/etc/passwd'))
blocked('sinal', errno.EPERM, lambda: os.kill(os.getppid(), 0))
s = socket.socket(socket.AF_UNIX)
blocked('soquete abstrato', errno.EPERM, lambda: s.connect('\0{name}'))
print('fim')
",
        outside = outside.display(),
        binary = env!("CARGO_BIN_EXE_nexus-confine"),
    );
    let output = confined(&project, &code);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "fim\n", "{errors}");
    assert_eq!(project.content("pasta/novo"), "x");
    assert!(project.outside_is_intact());
}

#[test]
fn dangerous_calls_are_refused() {
    let project = Project::with_commands("confine_calls", LONG);
    let code = format!(
        r"{HELPERS}
import fcntl
calls = dict(ptrace=101, process_vm_readv=310, process_vm_writev=311, kcmp=312,
    pidfd_getfd=438, process_madvise=440, mount=165, umount2=166, pivot_root=155, chroot=161,
    open_tree=428, move_mount=429, fsopen=430, fsconfig=431, fsmount=432, fspick=433,
    mount_setattr=442, open_tree_attr=467, unshare=272, setns=308, init_module=175,
    delete_module=176, finit_module=313, kexec_load=246, kexec_file_load=320, reboot=169,
    bpf=321, perf_event_open=298, userfaultfd=323, io_uring_setup=425, io_uring_enter=426,
    io_uring_register=427, add_key=248, request_key=249, keyctl=250, syslog=103, acct=163,
    swapon=167, swapoff=168, quotactl=179, quotactl_fd=443, settimeofday=164,
    clock_settime=227, sethostname=170, setdomainname=171, vhangup=153, fanotify_init=300,
    open_by_handle_at=304, iopl=172, ioperm=173, modify_ldt=154, personality=135, uselib=134)
P = errno.EPERM
for name, number in calls.items(): blocked(name, P, lambda: call(number, 0, 0, 0, 0, 0, 0))
for flag in (0x20000, 1 << 25, 1 << 26, 1 << 27, 1 << 28, 1 << 29, 1 << 30):
    blocked('clone %x' % flag, P, lambda: call(56, flag | 17, 0, 0, 0, 0))
blocked('clone3', errno.ENOSYS, lambda: call(435, 0, 0))
for family in (17, 38, 40, 31, 0): blocked('soquete %d' % family, P, lambda: call(41, family, 3, 0))
for family in (1, 2, 10, 16): call(41, family, 3 if family == 16 else 1, 0)
main, side = os.openpty()
for request in (0x5412, 0x541c, 0x5412 | 1 << 40):
    blocked('ioctl %x' % request, P, lambda: call(16, side, request, 0))
E = errno.EACCES
blocked('raiz', E, lambda: open('/novo', 'w'))
blocked('proc', E, lambda: open('/proc/self/comm', 'w'))
blocked('listar a raiz', E, lambda: os.listdir('/'))
print([l for l in open('/proc/self/status') if l.startswith(('NoNewPrivs', 'Seccomp:'))])
"
    );
    let output = project.python(&code).unwrap();
    assert_eq!(output.text, "['NoNewPrivs:\\t1\\n', 'Seccomp:\\t2\\n']\n");
}

#[test]
fn ordinary_programs_still_work() {
    let project = Project::with_commands("confine_ordinary", LONG);
    let code = r"
import multiprocessing, os, socket, subprocess, tempfile, threading, time
def work(queue): queue.put('filho')
if __name__ == '__main__':
    queue = multiprocessing.Queue()
    child = multiprocessing.Process(target=work, args=(queue,)); child.start()
    print(queue.get()); child.join()
    thread = threading.Thread(target=print, args=('linha',)); thread.start(); thread.join()
    server = socket.create_server(('127.0.0.1', 0))
    client = socket.create_connection(server.getsockname()); client.close()
    victim = subprocess.Popen(['sleep', '60']); victim.terminate(); print(victim.wait())
    with tempfile.NamedTemporaryFile() as file: file.write(b'x')
    open('/dev/null', 'w').write('x'); os.urandom(1)
    print(subprocess.check_output('echo fim | cat', shell=True, text=True), end='')
";
    project.write("comum.py", code);
    let run = serde_json::json!({"program": "python3", "args": ["comum.py"]});
    assert_eq!(
        project.text("run_command", &run),
        "filho\nlinha\n-15\nfim\n"
    );
}

#[test]
fn without_the_two_layers_nothing_runs() {
    let project = Project::new("confine_missing");
    let output = Command::new(env!("CARGO_BIN_EXE_nexus-confine"))
        .args([CONFINE, "--errado", "--", "/usr/bin/touch"])
        .arg(project.root().join("novo"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(126));
    // O filtro de fora faz o Landlock não existir, como em um Linux antigo.
    let codes: BTreeSet<_> = [true, false]
        .map(|has_landlock| start(&project.root(), has_landlock))
        .into();
    assert_eq!(codes, BTreeSet::from([Some(0), Some(126)]));
    assert!(!project.root().join("novo-false").exists());
    assert!(project.root().join("novo-true").exists());
}

fn start(root: &Path, has_landlock: bool) -> Option<i32> {
    // Um programa em Python instala o filtro: a biblioteca não o faria sem `unsafe`.
    let code = r"
import ctypes, os, struct, sys
if sys.argv[1] == 'false':
    ops = [(0x20, 0, 0, 0), (0x15, 0, 1, 444), (0x06, 0, 0, 0x50000 | 38), (0x06, 0, 0, 0x7fff0000)]
    raw = ctypes.create_string_buffer(b''.join(struct.pack('HBBI', *op) for op in ops))
    program = struct.pack('HxxxxxxQ', len(ops), ctypes.addressof(raw))
    libc = ctypes.CDLL(None)
    assert libc.prctl(38, 1, 0, 0, 0) == 0 and libc.prctl(22, 2, program) == 0
os.execv(sys.argv[2], sys.argv[2:])
";
    let status = Command::new("/usr/bin/python3")
        .args(["-c", code, &has_landlock.to_string()])
        .arg(env!("CARGO_BIN_EXE_nexus-confine"))
        .args([CONFINE, "--read", "/usr", "--write"])
        .arg(root)
        .args(["--", "/usr/bin/touch"])
        .arg(root.join(format!("novo-{has_landlock}")))
        .status()
        .unwrap();
    status.code()
}
