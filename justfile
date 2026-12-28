# Lista as receitas
default:
    @just --list

# Obrigatório antes de dizer que terminou
check: fmt clippy test doctest arch

fmt:
    cargo fmt --all --check

clippy:
    cargo clippy --workspace --all-targets --locked -- -D warnings

test:
    cargo nextest run --workspace --locked --status-level fail

doctest:
    cargo test --doc --workspace --locked --quiet

# Direção das dependências e arquivos de lint
arch:
    cargo run --quiet --locked -p xtask -- arch

# Dependências, vulnerabilidades e segredos no histórico
sec:
    cargo deny --locked check
    cargo audit --deny warnings
    gitleaks git --no-banner --redact .
