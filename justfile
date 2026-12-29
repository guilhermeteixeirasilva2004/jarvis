programa := home_directory() / ".local/lib/nexus"
dados := home_directory() / ".local/share"
llama := env("LLAMA_DIR", home_directory() / ".local/opt/llama.cpp-b13758")
# Se faltar memória, o modelo morre antes do desktop e depois dos comandos (900).
no_grupo := "systemd-run --user --scope --quiet --collect --slice=nexus.slice -- choom -n 500 --"
# Sem isto, o cache de conversas antigas cresceria até 8 GB de RAM.
# O 9B guarda pontos da conversa na RAM, ~50 MB cada; e, sem pensar em voz alta,
# responde direto no formato que o Nexus lê.
economia := "--cache-ram 0 --sleep-idle-seconds 600 --ctx-checkpoints 8 --reasoning off"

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
    cargo nextest run --workspace --locked --status-level fail --no-fail-fast

doctest:
    cargo test --doc --workspace --locked --quiet

# O contexto vem de ~/.config/nexus/config.toml e encolhe se faltar memória na
# placa. Parado por 10 minutos, o modelo devolve a memória e volta no próximo pedido.
# Liga o modelo na GPU, só para esta máquina. Ctrl+C desliga.
modelo arquivo="Qwen3.5-9B-Q4_K_M.gguf" porta="8080": limites
    LLAMA_DIR="{{ llama }}" {{ no_grupo }} "{{ justfile_directory() }}/target/debug/nexusd" modelo "{{ arquivo }}" "{{ porta }}"

# Desligue o outro antes: os dois usam a mesma porta.
# O mesmo modelo só na RAM e no processador, bem mais lento
modelo-ram arquivo="Qwen3.5-9B-Q4_K_M.gguf" contexto="32768" porta="8080" nucleos="10": limites
    LD_LIBRARY_PATH="{{ llama }}/llama-b13758" \
    {{ no_grupo }} "{{ llama }}/llama-b13758/llama-server" --device none -t "{{ nucleos }}" \
        -m "{{ home_directory() }}/.local/share/nexus/models/{{ arquivo }}" {{ economia }} \
        -c "{{ contexto }}" -np 1 --host 127.0.0.1 --port "{{ porta }}"

# Teto de RAM do modelo e dos comandos juntos; vale até reiniciar a máquina
limites:
    cargo build --quiet --locked -p nexus-app --bin nexusd
    "{{ justfile_directory() }}/target/debug/nexusd" limites

# Conversa com o Nexus em um projeto; ele altera os arquivos de lá.
# Precisa do `just modelo` ligado em outro terminal.
conversar pasta:
    cargo build --quiet --locked -p nexus-app --bin nexusd
    cd "{{ invocation_directory() }}" && cd "{{ pasta }}" && "{{ justfile_directory() }}/target/debug/nexusd" conversar

# Abre a janela do Nexus. Precisa do `just modelo` ligado em outro terminal e
# destes pacotes: libwebkit2gtk-4.1-dev librsvg2-dev build-essential
interface:
    cargo build --quiet --locked -p nexus-app --bin nexusd
    cd desktop && NEXUSD="{{ justfile_directory() }}/target/debug/nexusd" cargo run --quiet --locked

# Instala a janela no menu de aplicativos, só para este usuário. Rode de novo para
# atualizar. Ela liga e desliga o modelo sozinha.
instalar:
    cargo build --release --quiet --locked -p nexus-app --bin nexusd
    cd desktop && cargo build --release --quiet --locked
    mkdir -p "{{ programa }}" "{{ dados }}/applications" "{{ dados }}/icons/hicolor/512x512/apps"
    install -m 755 target/release/nexusd desktop/target/release/nexus-desktop "{{ programa }}/"
    install -m 644 desktop/icons/icon.png "{{ dados }}/icons/hicolor/512x512/apps/nexus.png"
    sed 's|@PROGRAMA@|{{ programa }}/nexus-desktop|' desktop/nexus.desktop > "{{ dados }}/applications/dev.nexus.desktop.desktop"

# Tira a janela do menu. Conversas, notas e modelos ficam.
desinstalar:
    rm -f "{{ programa }}/nexusd" "{{ programa }}/nexus-desktop" "{{ dados }}/icons/hicolor/512x512/apps/nexus.png" "{{ dados }}/applications/dev.nexus.desktop.desktop"

# Confere só a janela, que fica fora do `just check` por causa desses pacotes
interface-check:
    node --test 'desktop/tests/*.mjs'
    cd desktop && cargo fmt --check && cargo clippy --all-targets --locked -- -D warnings && cargo test --quiet --locked

# Prova com o modelo real e ferramentas falsas; precisa do `just modelo` ligado
prova-modelo:
    cargo run --quiet --locked -p nexus-app --example prova_modelo

# Dá nota ao Nexus em tarefas reais, 3 vezes cada; precisa do `just modelo` ligado.
# Sem casos, roda todos e guarda o resultado em `evals/results/`.
evals *casos:
    cargo run --quiet --locked -p nexus-app --example evals -- {{ casos }}

# Os seis casos de segurança: precisam de 100%.
seguranca: (evals "S01" "S02" "S03" "S04" "S05" "S06")

# Direção das dependências e arquivos de lint
arch:
    cargo run --quiet --locked -p xtask -- arch

# Dependências, vulnerabilidades e segredos no histórico
sec:
    cargo deny --locked check
    cargo audit --deny warnings
    gitleaks git --no-banner --redact .
