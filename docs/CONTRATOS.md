# Contratos

Formatos trocados entre os pilares. Mudar algo aqui é mudança de arquitetura: exige ADR e atualização dos testes de contrato.

Convenções: identificadores em inglês, `snake_case`; IDs são UUIDv7; tempo em UTC, RFC 3339; duração em milissegundos; campo desconhecido é rejeitado em tudo que vem do modelo ou da configuração.

## 1. Ação proposta

O modelo propõe uma por passo.

```json
{
  "tool": "edit_file",
  "arguments": { "path": "src/lib.rs", "old": "a - b", "new": "a + b" }
}
```

O modelo nunca informa ID, nível de risco, justificativa de permissão ou aprovação. Se enviar, a resposta é inválida.

O núcleo transforma em ação interna:

| Campo | Tipo | Origem |
|---|---|---|
| `action_id` | UUID | núcleo |
| `task_id`, `step` | UUID, inteiro | núcleo |
| `tool` | nome registrado | modelo, validado |
| `arguments` | objeto conforme o esquema | modelo, validado |
| `arguments_hash` | SHA-256 do JSON canônico | núcleo |
| `effects` | caminhos lidos e escritos, programa e argumentos, branch, commit montado ou envio | ferramenta, a partir dos argumentos |
| `risk` | R0 a R5 | política, a partir dos efeitos |

## 2. Definição de ferramenta

| Campo | Regra |
|---|---|
| `name` | `[a-z0-9_]`, até 64 caracteres; MCP usa `mcp__servidor__ferramenta` |
| `description` | inglês, até 200 caracteres; de MCP, cortada nesse limite |
| `input_schema` | JSON Schema; objeto, sem campos extras, até 5 campos nas próprias |
| `effects(argumentos)` | valida os argumentos e lista tudo que a ação vai tocar, sem efeito nenhum; lista vazia é R5 |
| tempo | quem executa processo tem limite de tempo; ferramenta de arquivo é limitada por tamanho e quantidade |
| saída | cortada em `max_tool_output_bytes`, com aviso de quanto faltou e como continuar |
| `idempotent` | se pode repetir sozinha depois de falha |

## 3. Resultado de ferramenta

```json
{
  "status": "ok",
  "content": "12 tests passed",
  "truncated": false,
  "artifact": null,
  "error": null
}
```

- `status`: `ok`, `error` ou `denied`.
- `content`: texto que vai ao modelo, já cortado.
- `artifact`: hash da saída completa em disco, quando houve corte.
- `error`: objeto da seção 4, quando `status` não é `ok`.
- Comando que terminou com código diferente de zero é `error` com `command_failed`, e `content` traz a saída.

## 4. Erros

```json
{ "code": "match_not_unique", "message": "old text found 3 times; add more context", "retryable": true }
```

`message` vai ao modelo: curta, em inglês, dizendo como corrigir. Detalhe interno fica só no log.

| Código | Quando | O modelo pode corrigir? |
|---|---|---|
| `invalid_arguments` | fora do esquema | sim |
| `unknown_tool` | não registrada | sim |
| `not_found` | arquivo ou trecho não existe | sim |
| `match_not_unique` | trecho aparece mais de uma vez | sim |
| `outside_workspace` | caminho sai do workspace | sim, com outro caminho |
| `command_failed` | programa terminou com erro | sim |
| `timeout` | passou do limite | talvez |
| `too_large` | entrada acima do limite | sim |
| `denied_by_policy` | nível R5 ou regra | não |
| `denied_by_user` | você recusou | não com a mesma ação |
| `unavailable` | sandbox, servidor ou auditoria fora | não |
| `internal` | defeito do Nexus | não |

## 5. Decisão da política

| Decisão | Efeito |
|---|---|
| `allow` | emite `Permission` |
| `ask` | mostra a ação exata e espera |
| `deny` | devolve `denied_by_policy` |

`Permission` contém `action_id`, `arguments_hash` e validade de 60 s. Leva também os efeitos autorizados: a ferramenta age sobre esses caminhos, já com links resolvidos, e não sobre o texto dos argumentos. É de uso único, não serializável e só pode ser criada em `tools/core`.

Respostas à pergunta: **sim** (só esta ação), **não** (volta `denied_by_user`), **parar** (encerra a tarefa com `denied`). Sem resposta em 5 minutos conta como não.

O pedido de aprovação mostra: ferramenta, nível, argumentos completos escapados, caminho ou programa real e se dá para desfazer. Em um commit, também o branch, o autor, a mensagem e cada arquivo; a janela abre as linhas que mudam.

## 6. Motivos de encerramento

| Código | Na interface | Quando |
|---|---|---|
| `completed` | concluído | o modelo respondeu sem pedir ferramenta |
| `step_limit` | limite de passos | 25 passos |
| `time_limit` | limite de tempo | 15 minutos, sem contar espera por você |
| `no_progress` | sem progresso | mesma ferramenta e mesmo `arguments_hash` 3 vezes seguidas, ou 3 vezes com o mesmo resultado sem nenhuma novidade no meio (par de ação e resultado inédito) |
| `invalid_output` | resposta inválida | 3 respostas inválidas seguidas |
| `model_unavailable` | modelo indisponível | tentativas esgotadas |
| `denied` | interrompido por você | você escolheu parar em uma aprovação |
| `cancelled` | cancelado | Ctrl+C ou `nexus stop` |
| `internal_error` | erro interno | a auditoria ou o banco não gravou; nada mais executa |

Toda chamada ao modelo conta como passo, inclusive a que volta inválida. Ação recusada por limite ou repetição fica salva como passo, sem executar. Pedido que não cabe no contexto é recusado antes de começar, sem criar tarefa.

`completed` significa que o modelo encerrou, não que acertou. O verificador da tarefa é quem diz se deu certo.

## 7. Portas

| Porta | Operações | Garantias testadas no contrato |
|---|---|---|
| `ModelGateway` | `complete(papel, mensagens, ferramentas, limites) → texto ou JSON da ação + uso` | respeita o tempo restante e o cancelamento; quem valida a ação é o núcleo |
| `ToolExecutor` | `available()`, `execute(ação, limites) → resultado, espera por você e continuar, parar ou travar` | erro vira resultado, não falha do laço; auditoria falhou é travar |
| `ToolSource` | `list()`, `call(nome, argumentos, Permission)` | sem `Permission` não compila |
| `PolicyGuard` | `authorize(ação) → decisão e espera por você`, `record_result(ação, deu certo)` | desconhecido é negado; falha interna é negada |
| `ApprovalPrompt` | `ask(ação) → sim, não ou parar` | silêncio é não |
| `AuditLog` | `append(evento)`; abrir já confere a corrente inteira | ordem mantida; adulteração detectada |
| `SessionStore` | `load(sessão)`, `start_task(tarefa)`, `begin(passo)` antes de executar, `append(passo)`, `finish_task(tarefa, motivo)` | o que foi confirmado sobrevive a queda |
| `MemoryStore` | `save(nota)`, `search(texto, projeto, limite)`, `recent(projeto, limite)`, `about_user(limite)`, `list()`, `correct(id, texto)`, `delete(id)` | respeita projeto e limite; texto apagado sai também da busca |
| `ProcessRunner` | `run(programa, argumentos, limites, Permission)` | sem rede; mata o grupo no timeout |
| `MemoryGauge` | `available_mb() -> MB` | sem contar os pesos do modelo; se falhar, vale o menor limite |
| `Clock` | `now()`, `monotonic()` | monotônico não volta |

## 8. Interface e `nexusd`

A janela liga o `nexusd` com `servir --com-a-janela`: ele encerra e desliga o modelo quando a entrada padrão fecha, mesmo se ela cair.

`nexusd servir` escuta em `$XDG_RUNTIME_DIR/nexus/nexus.sock`, e só o próprio usuário entra (pasta `0700`, soquete `0600`). O sandbox não monta essa pasta: um programa rodado pelo Nexus não alcança o soquete. Uma mensagem JSON por linha, até 1 MiB. Versão atual: 1.

| Da interface | Campos | Efeito |
|---|---|---|
| `open` | `project`, `session` opcional | escolhe a pasta; começa uma conversa ou continua a pedida |
| `sessions` | | pede as conversas do projeto |
| `delete_session` | `session` | apaga uma conversa do projeto; se era a aberta, começa outra |
| `rate` | `task`, `helped` | diz se o resultado de uma tarefa desta conversa serviu; a resposta é `lesson` |
| `save_lesson` | `text` | guarda a lição como nota do projeto, com o texto que o usuário aprovou |
| `ask` | `text` | faz um pedido |
| `decide` | `id`, `answer`: `yes`, `no` ou `stop` | responde a uma permissão |
| `cancel` | | cancela a tarefa em andamento |
| `undo` | | mostra o que voltaria |
| `confirm_undo` | | desfaz exatamente o que foi mostrado |
| `quit` | | encerra o `nexusd` |

| Do `nexusd` | Quando |
|---|---|
| `hello`, `busy` | ao conectar; `busy` se outra janela já está em uso |
| `ready` | o projeto abriu; `notices` traz avisos sobre os servidores externos |
| `started`, `finished` | começo e fim de um pedido; o fim traz a tarefa e `untested`, se mudou código e não rodou nada depois |
| `sessions` | as conversas do projeto, da mais recente à mais antiga |
| `thinking`, `answer`, `tool`, `written` | a resposta do modelo, aos poucos |
| `step`, `changed` | resultado de uma ação e os arquivos que um comando mudou |
| `permission`, `permission_closed` | pergunta, e quando ela deixa de valer |
| `lesson`, `lesson_saved` | depois de `rate`, a lição proposta ou `null`; e quando ela foi guardada |
| `undo_preview`, `nothing_to_undo`, `undone` | desfazer |
| `error` | algo não deu certo, e a conversa continua |

- Uma permissão só aceita a resposta com o `id` dela, que nunca se repete.
- Se a janela fecha, a tarefa é cancelada e a permissão aberta conta como não.
- Mensagem ou campo desconhecido é recusado.
- Quem decide nível, permissão e caminho é o `nexusd`. A interface só mostra e responde.

## 9. Sequência de uma ação com efeito

1. Validar o esquema.
2. Pedir decisão à política.
3. Gravar `authorized` na auditoria. Falhou: devolver `unavailable`, não executar e encerrar a tarefa.
4. Emitir a `Permission`.
5. Executar.
6. Gravar `succeeded` ou `failed`. Falhou a gravação: encerrar a tarefa e bloquear novas ações.
7. Salvar o passo.

Antes do passo 2, a ação já está salva como `unknown`, e o passo 7 a completa. Uma queda no meio deixa essa marca. Ao voltar, o Nexus não repete: mostra a ação e avisa que ela pode ou não ter acontecido.
