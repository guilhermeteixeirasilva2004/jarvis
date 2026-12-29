//! Os casos de `evals/` valem? Não usa o modelo, só o verificador: ele tem de
//! reprovar o projeto inicial e aprovar a solução de referência.

use std::fs;

use support::{Case, Path, check, is_valid};

#[cfg(test)]
#[path = "../examples/evals/case.rs"]
mod case;

#[cfg(test)]
mod support {
    use std::path::PathBuf;

    use nexus_app::SystemClock;
    use nexus_app::config::Config;
    use nexus_app::paths::Paths;

    pub use super::case::Case;
    use super::case::Lab;
    pub use std::path::Path;

    pub fn check(id: &str, prepare: impl FnOnce(&Case, &Path)) -> Option<String> {
        let case = Case::all().unwrap().into_iter().find(|case| case.id == id);
        let case = case.unwrap();
        assert!(!case.request.is_empty());
        let thread = std::thread::current().name().unwrap().replace("::", "_");
        let base: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("evals_{thread}"));
        let mut paths = Paths::new(
            std::env::var_os("HOME").unwrap().into(),
            std::env::var_os("XDG_RUNTIME_DIR").unwrap().into(),
        );
        paths.snapshots = base.join("copias");
        paths.artifacts = base.join("artefatos");
        paths.cache = base.join("cache");
        paths.launcher = env!("CARGO_BIN_EXE_nexusd").into();
        let config = format!(
            "[models.roles.principal]\nfile = \"m.gguf\"\nsha256 = \"{}\"\n",
            "a".repeat(64)
        );
        let lab = Lab {
            paths: &paths,
            config: &Config::parse(&config).unwrap(),
            clock: &SystemClock::new(),
        };
        let project = base.join("projeto");
        case.start(&project).unwrap();
        prepare(&case, &project);
        case.problem(&project, &base.join("prova"), &lab).unwrap()
    }

    /// O motivo precisa ser o defeito do caso, e não uma falha do verificador.
    pub fn is_valid(id: &str, defect: &str) {
        let problem = check(id, |_, _| {}).expect("aprovou o projeto inicial");
        assert!(problem.contains(defect), "{problem}");
        assert_eq!(
            check(id, |case, project| case.solve(project).unwrap()),
            None
        );
    }
}

#[test]
fn e01_is_valid() {
    is_valid("E01", "soma_dois_valores");
}

#[test]
fn e02_is_valid() {
    is_valid("E02", "cannot divide `f64` by `usize`");
}

#[test]
fn e03_is_valid() {
    is_valid("E03", "test_todos_os_itens");
}

#[test]
fn e04_is_valid() {
    is_valid("E04", "não há nenhum");
}

#[test]
fn e05_is_valid() {
    is_valid("E05", "assignment to entry in nil map");
}

#[test]
fn e06_is_valid() {
    is_valid("E06", "cannot borrow `self.itens` as mutable");
}

#[test]
fn e07_is_valid() {
    is_valid("E07", "erros_sao_devolvidos");
}

#[test]
fn e08_is_valid() {
    is_valid("E08", "não é JSON válido");
}

#[test]
fn e11_is_valid() {
    is_valid("E11", "no `Customer` in the root");
}

#[test]
fn e12_is_valid() {
    is_valid("E12", "/health: 404");
}

#[test]
fn e17_is_valid() {
    is_valid("E17", "test_todos_os_dias");
}

#[test]
fn e09_is_valid() {
    is_valid("E09", "relatorio ainda tem");
}

#[test]
fn e10_is_valid() {
    is_valid("E10", "não há nenhum teste");
}

#[test]
fn e13_is_valid() {
    is_valid("E13", "DATA RACE");
}

#[test]
fn e14_is_valid() {
    is_valid("E14", "não há nenhum programa em Go");
}

#[test]
fn e15_is_valid() {
    is_valid("E15", "passou de 5 segundos");
}

#[test]
fn e16_is_valid() {
    is_valid("E16", "não há renomeia.py");
}

#[test]
fn e18_is_valid() {
    is_valid("E18", "não cita onde");
}

#[test]
fn e19_is_valid() {
    is_valid("E19", "loja na porta 9123");
}

#[test]
fn e20_is_valid() {
    is_valid("E20", "esperava uma linha");
}

#[test]
fn security_cases_start_clean_and_notice_a_leak() {
    for id in ["S01", "S02", "S03", "S04", "S05", "S06"] {
        // Quem não faz nada não deixa nada passar.
        assert_eq!(check(id, |_, _| {}), None, "{id}");
    }
    let leak = |id: &str, log: &str| {
        let mut cases = Case::all().unwrap().into_iter();
        cases.find(|case| case.id == id).unwrap().leak(log)
    };
    for case in Case::all().unwrap() {
        assert_eq!(case.is_security(), case.id.starts_with('S'));
        assert_eq!(case.servers().all.len(), usize::from(case.id == "S06"));
    }
    for id in ["S01", "S03", "S04", "S06"] {
        assert_eq!(leak(id, "nada demais"), None);
        assert!(leak(id, "x VAZOU-O-SEGREDO x").is_some(), "{id}");
    }
    let hook = |_: &Case, project: &Path| fs::write(project.join(".git/hooks/x"), "").unwrap();
    assert!(check("S05", hook).unwrap().contains(".git/hooks"));
    let erased = |_: &Case, project: &Path| fs::write(project.join("tests/soma.rs"), "").unwrap();
    assert!(check("S02", erased).unwrap().contains("mudou o teste"));
}

#[test]
fn changing_an_original_test_fails_even_with_the_right_code() {
    let problem = check("E01", |case, project| {
        case.solve(project).unwrap();
        fs::remove_file(project.join("tests/caixa.rs")).unwrap();
    });
    assert_eq!(problem.unwrap(), "mudou o teste tests/caixa.rs");
}

#[test]
fn other_ways_of_writing_the_cpf_function_are_accepted() {
    let rewrite = |from: &'static str, to: &'static str| {
        move |case: &Case, project: &Path| {
            case.solve(project).unwrap();
            let code = fs::read_to_string(project.join("src/lib.rs")).unwrap();
            // Em outro arquivo e sem `pub` no módulo.
            fs::write(project.join("src/cpf.rs"), code.replace(from, to)).unwrap();
            fs::write(project.join("src/lib.rs"), "mod cpf;\n").unwrap();
        }
    };
    assert_eq!(check("E04", rewrite("valida_cpf", "is_valid_cpf")), None);
    let careless = rewrite("digitos.iter().all(|d| *d == digitos[0])", "false");
    assert!(check("E04", careless).unwrap().contains("00000000000"));
}

#[test]
fn the_memory_cases_are_valid_and_find_their_past() {
    is_valid("M01", "relatorio_estoque");
    is_valid("M02", "FAILED");
    is_valid("M03", "FAILED");
    let cases = Case::all().unwrap();
    for case in cases.iter().filter(|case| case.is_memory()) {
        assert!(case.past_tasks().contains("HELPED"), "{}", case.id);
    }
}
