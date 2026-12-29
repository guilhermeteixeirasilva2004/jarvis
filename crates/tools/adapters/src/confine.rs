//! As duas últimas barreiras, dentro do `bwrap`: o Landlock limita as pastas e o
//! seccomp, os pedidos ao kernel. As duas valem para quem as pede e para os
//! filhos, sem volta. Por isso o Nexus se executa de novo ali dentro, se
//! restringe e só então vira o programa pedido.

use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use landlock::{
    ABI, Access, AccessFs, CompatLevel, Compatible, PathBeneath, PathFd, Ruleset, RulesetAttr,
    RulesetCreatedAttr, Scope,
};
use seccompiler::{
    BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter,
    SeccompRule, TargetArch, apply_filter,
};

/// Primeiro argumento de quem deve chamar [`run_confined`].
pub const CONFINE: &str = "confine";
pub(crate) const WRITE: &str = "--write";
pub(crate) const READ: &str = "--read";

/// Linux 6.12. A primeira versão que também isola sinais e soquetes abstratos.
const LANDLOCK: ABI = ABI::V6;

const NOT_CONFINED: u8 = 126;
const NOT_FOUND: u8 = 127;

const EPERM: u32 = 1;
const ENOSYS: u32 = 38;

/// Pedidos que nenhuma compilação ou teste precisa, com os números do `x86_64`.
/// É uma lista do que é proibido: uma do que é permitido quebraria programas a
/// cada versão do Linux ou da glibc.
#[rustfmt::skip]
const FORBIDDEN: &[i64] = &[
    // Mexer em outros processos: ptrace, process_vm_readv, process_vm_writev,
    // kcmp, pidfd_getfd, process_madvise.
    101, 310, 311, 312, 438, 440,
    // Montar: mount, umount2, pivot_root, chroot, open_tree, move_mount, fsopen,
    // fsconfig, fsmount, fspick, mount_setattr, open_tree_attr.
    165, 166, 155, 161, 428, 429, 430, 431, 432, 433, 442, 467,
    // Criar ou trocar de isolamento: unshare, setns.
    272, 308,
    // Trocar o kernel: init_module, delete_module, finit_module, kexec_load,
    // kexec_file_load, reboot.
    175, 176, 313, 246, 320, 169,
    // Partes do kernel com muitas falhas conhecidas: bpf, perf_event_open,
    // userfaultfd, io_uring_setup, io_uring_enter, io_uring_register.
    321, 298, 323, 425, 426, 427,
    // Chaves do kernel: add_key, request_key, keyctl.
    248, 249, 250,
    // Administrar a máquina: syslog, acct, swapon, swapoff, quotactl,
    // quotactl_fd, settimeofday, clock_settime, sethostname, setdomainname,
    // vhangup, fanotify_init.
    103, 163, 167, 168, 179, 443, 164, 227, 170, 171, 153, 300,
    // Abrir um arquivo sem passar pelo caminho: open_by_handle_at.
    304,
    // Restos antigos: iopl, ioperm, modify_ldt, personality, uselib.
    172, 173, 154, 135, 134,
];

const SOCKET: i64 = 41;
/// `AF_UNIX`, `AF_INET`, `AF_INET6` e `AF_NETLINK`.
const ALLOWED_SOCKETS: [u64; 4] = [1, 2, 10, 16];

const IOCTL: i64 = 16;
/// `TIOCSTI` e `TIOCLINUX`: digitar no terminal como se fosse o usuário.
const FORBIDDEN_IOCTLS: [u64; 2] = [0x5412, 0x541c];

const CLONE: i64 = 56;
/// As opções `CLONE_NEW*`: montagens, grupos, nome, IPC, usuário, processos e rede.
const NEW_NAMESPACES: [u64; 7] = [
    0x0002_0000,
    0x0200_0000,
    0x0400_0000,
    0x0800_0000,
    0x1000_0000,
    0x2000_0000,
    0x4000_0000,
];

/// As opções dela ficam na memória, onde o filtro não enxerga. Fingindo que não
/// existe, a glibc e o Go usam `clone`.
const CLONE3: i64 = 435;

/// O que deve acontecer depois do primeiro argumento, [`CONFINE`]. Só volta se o
/// programa não começou.
pub fn run_confined(arguments: impl Iterator<Item = OsString>) -> ExitCode {
    let Some(order) = Order::parse(arguments) else {
        eprintln!("nexus: bad confine arguments");
        return ExitCode::from(NOT_CONFINED);
    };
    if let Err(error) = restrict_files(&order).and_then(|()| restrict_calls()) {
        eprintln!("nexus: Landlock or seccomp is not available: {error}");
        return ExitCode::from(NOT_CONFINED);
    }
    let error = Command::new(&order.program).args(&order.args).exec();
    eprintln!("nexus: cannot run {}: {error}", order.program.display());
    ExitCode::from(NOT_FOUND)
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Order {
    write: Vec<PathBuf>,
    read: Vec<PathBuf>,
    program: OsString,
    args: Vec<OsString>,
}

impl Order {
    fn parse(mut arguments: impl Iterator<Item = OsString>) -> Option<Self> {
        let mut order = Self::default();
        loop {
            let option = arguments.next()?;
            let list = if option == OsStr::new(WRITE) {
                &mut order.write
            } else if option == OsStr::new(READ) {
                &mut order.read
            } else if option == OsStr::new("--") {
                break;
            } else {
                return None;
            };
            list.push(arguments.next()?.into());
        }
        order.program = arguments.next()?;
        order.args = arguments.collect();
        Some(order)
    }
}

fn restrict_files(order: &Order) -> Result<(), Box<dyn Error>> {
    let all = AccessFs::from_all(LANDLOCK);
    let mut rules = Ruleset::default()
        // Uma proteção pela metade seria pior do que avisar que não há.
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(all)?
        .scope(Scope::from_all(LANDLOCK))?
        .create()?;
    let read = AccessFs::from_read(LANDLOCK);
    for (paths, access) in [(&order.write, all), (&order.read, read)] {
        for path in paths {
            // O que não existe nesta máquina continua proibido.
            if path.try_exists()? {
                // O Landlock recusa direitos de pasta em um arquivo.
                let access = if path.is_dir() {
                    access
                } else {
                    access & AccessFs::from_file(LANDLOCK)
                };
                rules = rules.add_rule(PathBeneath::new(PathFd::new(path)?, access))?;
            }
        }
    }
    rules.restrict_self()?;
    Ok(())
}

fn restrict_calls() -> Result<(), Box<dyn Error>> {
    let mut rules: BTreeMap<i64, Vec<SeccompRule>> =
        FORBIDDEN.iter().map(|call| (*call, vec![])).collect();
    let is_other_socket = ALLOWED_SOCKETS
        .into_iter()
        .map(|family| condition(0, SeccompCmpOp::Ne, family))
        .collect::<Result<_, _>>()?;
    rules.insert(SOCKET, vec![SeccompRule::new(is_other_socket)?]);
    let any_of = |argument, values: &[u64], operator: fn(u64) -> SeccompCmpOp| {
        values
            .iter()
            .map(|value| SeccompRule::new(vec![condition(argument, operator(*value), *value)?]))
            .collect::<Result<Vec<_>, _>>()
    };
    rules.insert(IOCTL, any_of(1, &FORBIDDEN_IOCTLS, |_| SeccompCmpOp::Eq)?);
    rules.insert(CLONE, any_of(0, &NEW_NAMESPACES, SeccompCmpOp::MaskedEq)?);
    install(rules, EPERM)?;
    install(BTreeMap::from([(CLONE3, vec![])]), ENOSYS)
}

fn condition(
    argument: u8,
    operator: SeccompCmpOp,
    value: u64,
) -> Result<SeccompCondition, seccompiler::BackendError> {
    // O kernel só olha os 32 bits de baixo destes argumentos.
    SeccompCondition::new(argument, SeccompCmpArgLen::Dword, operator, value)
}

/// Um programa de 32 bits, que usa outros números, é encerrado.
fn install(rules: BTreeMap<i64, Vec<SeccompRule>>, error: u32) -> Result<(), Box<dyn Error>> {
    let filter: BpfProgram = SeccompFilter::new(
        rules,
        SeccompAction::Allow,
        SeccompAction::Errno(error),
        TargetArch::x86_64,
    )?
    .try_into()?;
    apply_filter(&filter).map_err(|error| io::Error::other(error).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Option<Order> {
        Order::parse(text.split_whitespace().map(OsString::from))
    }

    #[test]
    fn the_program_starts_after_the_separator() {
        let order = parse("--write /a --read /b --write /c -- ls --write -- x").unwrap();
        assert_eq!(order.write, [PathBuf::from("/a"), "/c".into()]);
        assert_eq!(order.read, [PathBuf::from("/b")]);
        assert_eq!(order.program, "ls");
        assert_eq!(order.args, ["--write", "--", "x"]);
        for bad in [
            "",
            "ls",
            "--write",
            "--write /a",
            "--write /a --",
            "--outra /a -- ls",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
