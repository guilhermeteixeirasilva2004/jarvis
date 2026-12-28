//! Direção das dependências: `app → adapters → core → kernel`.
//! Regras em `PROJETO.md`, seção 6.

use std::path::Path;

use crate::metadata::{Dependency, Package, Workspace};

/// Bibliotecas externas aceitas em `kernel` e `core`. O padrão é negar: incluir
/// uma aqui exige que ela não faça E/S nem leia relógio ou aleatoriedade.
/// `uuid` só é pura sem os recursos `v4`, `v7` e afins, que leem relógio ou
/// sorteiam números.
const PURE_LIBRARIES: &[&str] = &[
    "metrics",
    "serde",
    "serde_json",
    "sha2",
    "thiserror",
    "tracing",
    "uuid",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Layer {
    Kernel,
    Core(String),
    Adapters(String),
    Telemetry,
    App,
    Tooling,
}

impl Layer {
    pub fn of(dir: &Path) -> Option<Self> {
        let parts: Option<Vec<&str>> = dir.iter().map(|part| part.to_str()).collect();
        match parts?.as_slice() {
            ["xtask"] => Some(Self::Tooling),
            ["crates", "kernel"] => Some(Self::Kernel),
            ["crates", "telemetry"] => Some(Self::Telemetry),
            ["crates", "app"] => Some(Self::App),
            ["crates", module, "core"] => Some(Self::Core((*module).to_owned())),
            ["crates", module, "adapters"] => Some(Self::Adapters((*module).to_owned())),
            _ => None,
        }
    }

    /// Domínio: não pode fazer E/S.
    pub fn is_domain(&self) -> bool {
        matches!(self, Self::Kernel | Self::Core(_))
    }

    fn package_name(&self) -> String {
        match self {
            Self::Kernel => "jarvis-kernel".to_owned(),
            Self::Core(module) => format!("jarvis-{module}-core"),
            Self::Adapters(module) => format!("jarvis-{module}-adapters"),
            Self::Telemetry => "jarvis-telemetry".to_owned(),
            Self::App => "jarvis-app".to_owned(),
            Self::Tooling => "xtask".to_owned(),
        }
    }

    fn may_use(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::App, target) => !matches!(target, Self::App | Self::Tooling),
            (Self::Core(_) | Self::Adapters(_) | Self::Telemetry, Self::Kernel) => true,
            (Self::Adapters(mine), Self::Core(theirs)) => mine == theirs,
            _ => false,
        }
    }
}

pub fn check(workspace: &Workspace) -> Vec<String> {
    workspace
        .packages
        .iter()
        .flat_map(|package| check_package(workspace, package))
        .collect()
}

fn check_package(workspace: &Workspace, package: &Package) -> Vec<String> {
    let name = &package.name;
    let Some(layer) = workspace.relative(package.dir()).and_then(Layer::of) else {
        return vec![format!("`{name}` está fora da estrutura de crates")];
    };
    let mut violations = Vec::new();
    let expected = layer.package_name();
    if *name != expected {
        violations.push(format!("`{name}` deveria se chamar `{expected}`"));
    }
    violations.extend(
        package
            .dependencies
            .iter()
            .filter(|dependency| !allowed(workspace, &layer, dependency))
            .map(|dependency| format!("`{name}` não pode depender de `{}`", dependency.name)),
    );
    violations
}

fn allowed(workspace: &Workspace, layer: &Layer, dependency: &Dependency) -> bool {
    match &dependency.path {
        Some(path) => workspace
            .relative(path)
            .and_then(Layer::of)
            .is_some_and(|target| layer.may_use(&target)),
        // Biblioteca de teste não entra no binário, então o domínio pode usá-la.
        None => {
            !layer.is_domain()
                || dependency.kind.as_deref() == Some("dev")
                || PURE_LIBRARIES.contains(&dependency.name.as_str())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn external(name: &str, kind: Option<&str>) -> Dependency {
        Dependency {
            name: name.to_owned(),
            kind: kind.map(str::to_owned),
            path: None,
        }
    }

    fn local(dir: &str) -> Dependency {
        Dependency {
            name: dir.to_owned(),
            kind: None,
            path: Some(Path::new("/w").join(dir)),
        }
    }

    fn violations(dir: &str, dependencies: Vec<Dependency>) -> Vec<String> {
        let name = Layer::of(Path::new(dir))
            .map_or_else(|| "solto".to_owned(), |layer| layer.package_name());
        check(&Workspace {
            workspace_root: "/w".into(),
            packages: vec![Package {
                name,
                manifest_path: Path::new("/w").join(dir).join("Cargo.toml"),
                dependencies,
            }],
        })
    }

    #[test]
    fn local_dependencies_follow_the_documented_direction() {
        let dirs = [
            "crates/kernel",
            "crates/agent/core",
            "crates/agent/adapters",
            "crates/tools/core",
            "crates/tools/adapters",
            "crates/telemetry",
            "crates/app",
            "xtask",
        ];
        let expected = [
            ("crates/agent/core", "crates/kernel"),
            ("crates/agent/adapters", "crates/kernel"),
            ("crates/agent/adapters", "crates/agent/core"),
            ("crates/tools/core", "crates/kernel"),
            ("crates/tools/adapters", "crates/kernel"),
            ("crates/tools/adapters", "crates/tools/core"),
            ("crates/telemetry", "crates/kernel"),
            ("crates/app", "crates/kernel"),
            ("crates/app", "crates/agent/core"),
            ("crates/app", "crates/agent/adapters"),
            ("crates/app", "crates/tools/core"),
            ("crates/app", "crates/tools/adapters"),
            ("crates/app", "crates/telemetry"),
        ];
        for from in dirs {
            for to in dirs {
                assert_eq!(
                    violations(from, vec![local(to)]).is_empty(),
                    expected.contains(&(from, to)),
                    "{from} -> {to}"
                );
            }
        }
    }

    #[test]
    fn domain_rejects_libraries_outside_the_list() {
        for dir in ["crates/kernel", "crates/agent/core"] {
            for name in ["tokio", "reqwest", "sqlx", "desconhecida"] {
                assert_eq!(violations(dir, vec![external(name, None)]).len(), 1);
                assert_eq!(
                    violations(dir, vec![external(name, Some("build"))]).len(),
                    1
                );
            }
            assert!(violations(dir, vec![external("thiserror", None)]).is_empty());
        }
    }

    #[test]
    fn domain_accepts_test_libraries_but_not_other_modules() {
        assert!(violations("crates/agent/core", vec![external("insta", Some("dev"))]).is_empty());
        let mut other = local("crates/tools/core");
        other.kind = Some("dev".to_owned());
        assert_eq!(violations("crates/agent/core", vec![other]).len(), 1);
    }

    #[test]
    fn adapters_accept_io_libraries() {
        assert!(violations("crates/agent/adapters", vec![external("tokio", None)]).is_empty());
    }

    #[test]
    fn rejects_paths_outside_the_structure() {
        assert_eq!(violations("crates/agent/extra", vec![]).len(), 1);
        let mut outside = local("x");
        outside.path = Some("/outro/lugar".into());
        assert_eq!(violations("crates/app", vec![outside]).len(), 1);
    }

    #[test]
    fn rejects_unexpected_package_name() {
        let workspace = Workspace {
            workspace_root: "/w".into(),
            packages: vec![Package {
                name: "core".to_owned(),
                manifest_path: "/w/crates/agent/core/Cargo.toml".into(),
                dependencies: vec![],
            }],
        };
        assert_eq!(
            check(&workspace),
            ["`core` deveria se chamar `jarvis-agent-core`"]
        );
    }
}
