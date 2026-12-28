//! Arquivos que ligam cada crate às regras comuns. Sem eles, o crate escaparia
//! dos lints sem nenhum aviso.

use std::fs;

use crate::metadata::Workspace;
use crate::rules::Layer;

const DOMAIN_CLIPPY: &str = "crates/kernel/clippy.toml";

pub fn check(workspace: &Workspace) -> Vec<String> {
    let mut violations = Vec::new();
    let domain_rules = fs::read_to_string(workspace.workspace_root.join(DOMAIN_CLIPPY)).ok();
    if domain_rules.is_none() {
        violations.push(format!("não consegui ler `{DOMAIN_CLIPPY}`"));
    }
    for package in &workspace.packages {
        let name = &package.name;
        let manifest = fs::read_to_string(&package.manifest_path).unwrap_or_default();
        if !inherits_lints(&manifest) {
            violations.push(format!(
                "`{name}` precisa de `[lints]` com `workspace = true`"
            ));
        }
        let is_domain = workspace
            .relative(package.dir())
            .and_then(Layer::of)
            .is_some_and(|layer| layer.is_domain());
        let own_rules = fs::read_to_string(package.dir().join("clippy.toml")).ok();
        if is_domain && own_rules != domain_rules {
            violations.push(format!(
                "`{name}` precisa de um `clippy.toml` idêntico a `{DOMAIN_CLIPPY}`"
            ));
        }
    }
    violations
}

fn inherits_lints(manifest: &str) -> bool {
    manifest
        .lines()
        .map(str::trim)
        .skip_while(|line| *line != "[lints]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .any(|line| line == "workspace = true")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_inherited_lints() {
        assert!(inherits_lints(
            "[package]\nname = \"a\"\n\n[lints]\nworkspace = true\n"
        ));
    }

    #[test]
    fn rejects_missing_or_misplaced_lints() {
        for manifest in [
            "",
            "[package]\nworkspace = true\n",
            "[lints]\n\n[dependencies]\nworkspace = true\n",
            "# [lints]\nworkspace = true\n",
        ] {
            assert!(!inherits_lints(manifest), "{manifest:?}");
        }
    }
}
