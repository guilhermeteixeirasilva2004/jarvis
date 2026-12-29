llama := env("LLAMA_DIR", home_directory() / ".local/opt/llama.cpp-b13758")
# Se faltar memória, o modelo morre antes do desktop e depois dos comandos (900).
no_grupo := "systemd-run --user --scope --quiet --collect --slice=jarvis.slice -- choom -n 500 --"
# Sem isto, o cache de conversas antigas cresceria até 8 GB de RAM.
# O 9B guarda pontos da conversa na RAM, ~50 MB cada; e, sem pensar em voz alta,
# responde direto no formato que o Jarvis lê.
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

# O contexto vem de ~/.config/jarvis/config.toml e encolhe se faltar memória na
# placa. Parado por 10 minutos, o modelo devolve a memória e volta no próximo pedido.
# Liga o modelo na GPU, só para esta máquina. Ctrl+C desliga.
modelo arquivo="Qwen3.5-9B-Q4_K_M.gguf" porta="8080": limites
    ajuste=$("{{ justfile_directory() }}/target/debug/jarvisd" ajuste) && \
    LD_LIBRARY_PATH="{{ llama }}/llama-b13758:{{ llama }}/cudart-llama-b13758-bin-ubuntu-cuda-12.8-x64" \
    {{ no_grupo }} "{{ llama }}/llama-b13758/llama-server" \
        -m "{{ home_directory() }}/.local/share/jarvis/models/{{ arquivo }}" \
        $ajuste -fa on -ctk q8_0 -ctv q8_0 {{ economia }} \
        -np 1 --host 127.0.0.1 --port "{{ porta }}"

# Desligue o outro antes: os dois usam a mesma porta.
# O mesmo modelo só na RAM e no processador, bem mais lento
modelo-ram arquivo="Qwen3.5-9B-Q4_K_M.gguf" contexto="32768" porta="8080" nucleos="10": limites
    LD_LIBRARY_PATH="{{ llama }}/llama-b13758" \
    {{ no_grupo }} "{{ llama }}/llama-b13758/llama-server" --device none -t "{{ nucleos }}" \
        -m "{{ home_directory() }}/.local/share/jarvis/models/{{ arquivo }}" {{ economia }} \
        -c "{{ contexto }}" -np 1 --host 127.0.0.1 --port "{{ porta }}"

# Teto de RAM do modelo e dos comandos juntos; vale até reiniciar a máquina
limites:
    cargo build --quiet --locked -p jarvis-app --bin jarvisd
    "{{ justfile_directory() }}/target/debug/jarvisd" limites

# Conversa com o Jarvis em um projeto; ele altera os arquivos de lá.
# Precisa do `just modelo` ligado em outro terminal.
conversar pasta:
    cargo build --quiet --locked -p jarvis-app --bin jarvisd
    cd "{{ invocation_directory() }}" && cd "{{ pasta }}" && "{{ justfile_directory() }}/target/debug/jarvisd" conversar

# Abre a janela do Jarvis. Precisa do `just modelo` ligado em outro terminal e
# destes pacotes: libwebkit2gtk-4.1-dev librsvg2-dev build-essential
interface:
    cargo build --quiet --locked -p jarvis-app --bin jarvisd
    cd desktop && JARVISD="{{ justfile_directory() }}/target/debug/jarvisd" cargo run --quiet --locked

# Confere só a janela, que fica fora do `just check` por causa desses pacotes
interface-check:
    cd desktop && cargo fmt --check && cargo clippy --all-targets --locked -- -D warnings

# Prova com o modelo real e ferramentas falsas; precisa do `just modelo` ligado
prova-modelo:
    cargo run --quiet --locked -p jarvis-app --example prova_modelo

# Dá nota ao Jarvis em tarefas reais, 3 vezes cada; precisa do `just modelo` ligado.
# Sem casos, roda todos e guarda o resultado em `evals/results/`.
evals *casos:
    cargo run --quiet --locked -p jarvis-app --example evals -- {{ casos }}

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
