# Dados e configuração

## 1. Pastas

| Caminho | Conteúdo | Permissão |
|---|---|---|
| `~/.config/nexus/config.toml` | configuração | `0600` |
| `~/.config/nexus/github-token` | chave do GitHub criada pelo usuário, só para `git_push`; opcional | `0600`, obrigatório |
| `~/.local/share/nexus/nexus.db` | sessões, passos, notas | `0600` |
| `~/.local/share/nexus/nexus.db.vN.bak` | cópia feita antes de atualizar o banco da versão N | `0600` |
| `~/.local/share/nexus/audit/AAAA-MM.db` | auditoria, um arquivo por mês | `0600` |
| `~/.local/share/nexus/audit/head` | número e hash do último registro da auditoria | `0600` |
| `~/.local/share/nexus/audit/lock` | trava: só um processo do Nexus por vez | `0600` |
| `~/.local/share/nexus/artifacts/` | saídas completas, nome é o SHA-256 | `0600` |
| `~/.local/share/nexus/snapshots/` | histórico para o `nexusd desfazer`: `contents/` (o nome é o SHA-256), `records/` (uma ação por arquivo, o nome é o `action_id`) e `indexes/` (último estado de cada projeto) | `0600` |
| `~/.local/share/nexus/cache/` | dependências baixadas, compilação do Go e uma cópia do `nexusd` (`launcher`), só para o sandbox | pasta `0700` |
| `~/.local/share/nexus/mcp.json` | SHA-256 da descrição e do formato de cada ferramenta externa aceita; `nexusd mcp` mostra e `nexusd mcp aceitar SERVIDOR` atualiza | `0600` |
| `~/.local/state/nexus/logs/` | logs JSON, rotação diária | `0600` |
| `~/.local/share/nexus/models/` | modelos `.gguf` | `0600` |
| `~/.local/state/nexus/model-check` | última conferência do SHA-256 do modelo | `0600` |
| `$XDG_RUNTIME_DIR/nexus/nexus.sock` | soquete da interface, enquanto o `nexusd servir` está ligado | `0600`, pasta `0700` |
| `~/.local/state/nexus/metrics.prom` | métricas do último processo | `0600` |

Pastas em `0700`. O Nexus se recusa a iniciar se a configuração puder ser escrita por outro usuário. Configuração dentro do workspace é ignorada, com aviso.

## 2. Banco principal

SQLite em WAL, `foreign_keys = ON`. Versão do esquema em `PRAGMA user_version`. Migração só anda para a frente, em transação, com cópia do banco antes.

```sql
CREATE TABLE agent_sessions (
  id          TEXT PRIMARY KEY,
  workspace   TEXT NOT NULL,
  created_at  TEXT NOT NULL
) STRICT;

CREATE TABLE agent_tasks (
  id          TEXT PRIMARY KEY,
  session_id  TEXT NOT NULL REFERENCES agent_sessions(id) ON DELETE CASCADE,
  request     TEXT NOT NULL,
  model       TEXT NOT NULL,
  prompt_version TEXT NOT NULL,
  stop_reason TEXT CHECK (stop_reason IN ('completed','step_limit','time_limit','no_progress',
              'invalid_output','model_unavailable','denied','cancelled','internal_error')),
  started_at  TEXT NOT NULL,
  finished_at TEXT,
  helped      INTEGER CHECK (helped IN (0, 1)),  -- serviu ou não, dito pelo usuário
  undone      INTEGER NOT NULL DEFAULT 0 CHECK (undone IN (0, 1))  -- algo dela foi desfeito
) STRICT;
CREATE INDEX agent_tasks_session ON agent_tasks(session_id, started_at);

CREATE TABLE agent_steps (
  task_id     TEXT NOT NULL REFERENCES agent_tasks(id) ON DELETE CASCADE,
  step        INTEGER NOT NULL CHECK (step >= 1),
  action_id   TEXT UNIQUE,
  tool        TEXT,
  arguments   TEXT CHECK (arguments IS NULL OR json_valid(arguments)),
  status      TEXT NOT NULL CHECK (status IN ('ok','error','denied','unknown','final')),
  content     TEXT NOT NULL,
  artifact    TEXT,
  tokens_in   INTEGER NOT NULL DEFAULT 0,
  tokens_out  INTEGER NOT NULL DEFAULT 0,
  duration_ms INTEGER NOT NULL,
  PRIMARY KEY (task_id, step)
) STRICT;

CREATE TABLE memory_notes (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  project     TEXT,
  body        TEXT NOT NULL CHECK (length(body) BETWEEN 1 AND 500),
  source      TEXT NOT NULL CHECK (source IN ('user','agent')),
  created_at  TEXT NOT NULL
) STRICT;

CREATE VIRTUAL TABLE memory_notes_fts USING fts5(
  body, content='memory_notes', content_rowid='id',
  tokenize="unicode61 remove_diacritics 2"
);
-- Sem isto, a busca guardaria o texto de notas apagadas.
INSERT INTO memory_notes_fts(memory_notes_fts, rank) VALUES ('secure-delete', 1);

CREATE TRIGGER memory_notes_ai AFTER INSERT ON memory_notes BEGIN
  INSERT INTO memory_notes_fts(rowid, body) VALUES (new.id, new.body);
END;
CREATE TRIGGER memory_notes_ad AFTER DELETE ON memory_notes BEGIN
  INSERT INTO memory_notes_fts(memory_notes_fts, rowid, body) VALUES ('delete', old.id, old.body);
END;
CREATE TRIGGER memory_notes_au AFTER UPDATE ON memory_notes BEGIN
  INSERT INTO memory_notes_fts(memory_notes_fts, rowid, body) VALUES ('delete', old.id, old.body);
  INSERT INTO memory_notes_fts(rowid, body) VALUES (new.id, new.body);
END;
```

Um passo que executa algo é gravado como `unknown` antes da ação e completado depois. Tarefa sem `finished_at` na partida foi cortada por uma queda: o Nexus avisa, encerra com `internal_error` e deixa o passo como `unknown`.

O prefixo da tabela indica o módulo dono. Nenhum outro módulo lê ou escreve nela. `project` nulo significa nota global. IDs de nota são inteiros porque a busca textual exige.

## 3. Banco de auditoria

```sql
CREATE TABLE audit_events (
  seq        INTEGER PRIMARY KEY,
  at         TEXT NOT NULL,
  action_id  TEXT NOT NULL,
  event      TEXT NOT NULL CHECK (event IN ('denied','authorized','succeeded','failed')),
  tool       TEXT NOT NULL,
  risk       TEXT NOT NULL CHECK (risk IN ('R0','R1','R2','R3','R4','R5')),
  decided_by TEXT NOT NULL CHECK (decided_by IN ('policy','user')),
  detail     TEXT NOT NULL,
  prev_hash  TEXT NOT NULL,
  hash       TEXT NOT NULL UNIQUE
) STRICT;

CREATE TRIGGER audit_no_update BEFORE UPDATE ON audit_events
BEGIN SELECT RAISE(ABORT, 'audit is append-only'); END;
CREATE TRIGGER audit_no_delete BEFORE DELETE ON audit_events
BEGIN SELECT RAISE(ABORT, 'audit is append-only'); END;
```

- `hash` = SHA-256 do registro em JSON, com os campos na ordem da tabela e `prev_hash` incluído.
- O primeiro evento do mês aponta para o último hash do mês anterior.
- A retenção de 1 ano apaga arquivos inteiros. O último hash apagado fica registrado para a corrente continuar verificável.
- A limpeza da auditoria ainda não existe. Ela vai precisar guardar o último hash apagado, porque hoje a conferência começa no primeiro registro.
- `head` guarda o número e o hash do último registro. Um registro a mais que o `head` é uma queda no meio da gravação, e é aceito; qualquer outra diferença é adulteração.
- A corrente inteira é conferida a cada partida. Se não bater, o Nexus não inicia. Falha ao gravar bloqueia novas ações até reiniciar.
- `detail` guarda caminhos, programa, quantidade de argumentos e o hash deles; de um commit, o branch, a quantidade de arquivos e o hash da árvore; de um envio, o endereço, o branch e o commit. Conteúdo de arquivo e argumentos não, porque podem ter segredos.
- Limite conhecido: quem já controla o seu usuário pode refazer a corrente e o `head`. Ela detecta alteração parcial, não um invasor completo.

## 4. Retenção

| Dado | Prazo |
|---|---|
| conversas: sessões, passos e se o resultado serviu | até você apagar, só neste computador (ADR 059) |
| artefatos | 14 dias |
| snapshots | 30 dias, e no máximo 5 GB: passando disso, sai o mais antigo |
| logs | 14 dias |
| auditoria | 1 ano |
| notas | até você apagar |

A limpeza roda ao iniciar e nunca durante uma tarefa. Artefatos contam do último uso. Uma conversa sem nenhum pedido some depois de 1 dia. A da auditoria ainda não existe.

## 5. Configuração

Hoje valem `[agent]`, `[context]`, `[memory]`, `[models]`, `[policy]`, `[sandbox]` e `telemetry.log_level`. As outras opções abaixo são recusadas até a etapa que as usa, para nada ser aceito e ignorado.

Campo desconhecido ou valor fora da faixa impede o início, com mensagem clara. Todos têm padrão, exceto o arquivo do modelo.

```toml
[agent]
max_steps = 25
max_minutes = 15
max_invalid_outputs = 3

[context]
window_tokens = 32768
reserve_output_tokens = 3000
max_tool_output_bytes = 8192

[memory]
reserve_mb = 4096                    # RAM para o resto da máquina; o Nexus inteiro usa no máximo o que sobra
vram_reserve_mb = 768                 # VRAM livre além da que o desktop usa; se faltar, o contexto encolhe
past_tasks = true                     # levar ao modelo até 3 tarefas parecidas de outras conversas

[models]
endpoint = "http://127.0.0.1:8080"   # só endereço local é aceito
connect_timeout_ms = 2000
request_timeout_ms = 300000

[models.roles.principal]
file = "Qwen3.5-9B-Q4_K_M.gguf"
sha256 = ""                          # obrigatório; preencher ao baixar
temperature = 0.2

[policy]
allowed_programs = ["cargo", "rustc", "go", "python3", "node", "git"]
approval_timeout_s = 300

[sandbox]
timeout_s = 120
memory_mb = 4096                     # o máximo; com pouca RAM livre, o comando recebe menos
max_processes = 128                  # conta também as threads

[telemetry]
log_level = "info"
trace_content = false

# Exemplo de servidor MCP. Nenhum vem ativo, e nenhum tem rede.
# [mcp.notas]                          # só a-z e 0-9
# command = "/usr/bin/python3"         # caminho completo
# args = ["/home/voce/mcp/notas.py"]
# folders = ["/home/voce/mcp"]         # o que ele pode ler fora do projeto
# memory_mb = 512
# tools = { buscar = "R0", apagar = "R3" }   # ou só ["buscar"]: todas em R3
```

Nenhuma opção desliga política, auditoria ou sandbox. R5 não pode ser rebaixado pela configuração: `sudo`, `sh`, `docker` e parecidos em `allowed_programs` impedem o início.

## 6. Compilar sem rede

O sandbox não tem rede, então dependência nova não baixa sozinha. `cargo fetch` (com ou sem `--locked`) e `go mod download` são ações R3: pedem aprovação e rodam com rede, mas sem compilar nada. Só essas formas exatas têm rede. O `.cargo/config.toml` do projeto não vale durante o `cargo fetch` (ADR 039). A compilação roda depois, sem ela.

O que é baixado fica em `~/.local/share/nexus/cache/`, só leitura fora do download. O seu `~/.cargo` não é usado nem alterado. Ainda não há limpeza desse cache.
