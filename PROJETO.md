# Projeto Nexus

Documento de referência. As regras do dia a dia ficam em `CLAUDE.md`; aqui ficam o porquê e o detalhe. Leia por seção.

| Documento | Conteúdo |
|---|---|
| `docs/CONTRATOS.md` | formatos de ação, resultado, erro, permissão e portas |
| `docs/DADOS.md` | pastas, tabelas, retenção e configuração |
| `docs/PROMPT.md` | instruções do modelo e montagem do contexto |
| `docs/AVALIACAO.md` | 20 tarefas e 6 casos de segurança |
| `docs/BACKLOG.md` | riscos, medição, etapas e fluxo de trabalho |

Se houver conflito, vale o documento específico.

Status: planejamento concluído; M1 e etapas 1 a 8 concluídas; próxima é a etapa 9 (ordem da ADR 017) de `docs/BACKLOG.md`. Última revisão: 2026-12-28.

## 1. O que é e para que serve

Nexus é um assistente pessoal que roda no seu próprio PC. Você pede algo em linguagem natural e ele planeja, executa com ferramentas reais, confere o resultado e mostra o que fez.

Ele serve para três coisas, nesta ordem de prioridade:

1. **Programar.** Criar e alterar softwares: ler o código, editar, compilar, testar e corrigir até passar.
2. **Operar softwares de terceiros por código.** Gerar uma planilha no LibreOffice, um desenho técnico em DXF para o LibreCAD, um modelo 3D no Blender ou uma cena no Bevy.
3. **Controlar o PC.** Arquivos, processos e aplicativos, dentro de permissões explícitas.

Princípios do produto:

- **Local primeiro.** Modelo, dados e telemetria ficam na máquina.
- **O modelo é peça trocável.** Trocar de modelo ou motor não altera o núcleo.
- **Verificar vale mais que confiar.** Nada é "feito" sem uma checagem automática: compilou, testou, o arquivo abriu.
- **Você manda.** Ação arriscada pede confirmação e fica registrada.

## 2. Como funciona

```
você → interface → agente → modelo propõe uma ação (JSON)
                     ↑              ↓
                     │      validação do esquema
                     │              ↓
                     │      PolicyGuard: permite, pergunta ou nega
                     │              ↓
                     │      ferramenta roda no sandbox
                     │              ↓
                     └── resultado verificado e resumido
```

Exemplo: "crie um suporte de monitor de 20 cm".

1. O agente monta um plano curto e salva em disco.
2. O modelo propõe `blender.run_script` com o script gerado.
3. O `PolicyGuard` classifica como execução em sandbox e permite.
4. O adaptador roda o Blender sem janela e exporta o arquivo.
5. O verificador confere se o arquivo existe, se a malha é fechada e se as dimensões batem.
6. Falhou? O erro resumido volta ao modelo, com limite de tentativas.

Os motivos de encerramento estão em `docs/CONTRATOS.md`, seção 6.

## 3. Escopo

**Dentro:** um usuário, uma máquina Linux, uso por terminal, softwares preferencialmente open source, extensão por MCP.

**Fora, por enquanto:** multiusuário, nuvem, celular, microsserviços, pré-treino de modelo, ações financeiras e login em contas.

**Projeto separado:** o motor de inferência próprio em Rust. O Nexus só enxerga a porta `ModelGateway`, então o motor entra depois como mais um adaptador.

## 4. Fases

Uma fase só começa quando o critério da anterior foi atingido.

| Fase | Entrega | Critério de saída |
|---|---|---|
| 0. Fundação | workspace, `justfile`, CI, lints, sandbox mínimo, telemetria básica | `just check` e `just sec` passam em máquina limpa |
| 1. Pilares | versão mínima dos 7 pilares da seção 14, na ordem da seção 14.9 | corrige um teste quebrado em projeto de exemplo, e uma ferramenta MCP roda sob a mesma política |
| 2. Programador | plano em disco, ciclo compilar e testar, git, resumo de contexto | pelo menos 70% de sucesso em 20 tarefas de `evals/` |
| 3. Primeiros softwares | LibreOffice e geração de DXF | gera, valida e reabre os arquivos sem você intervir |
| 4. Criação 3D | Blender e Bevy | cria uma cena a partir de um pedido e verifica o resultado |
| 5. Extensão | RAG, mais servidores MCP, Nexus como servidor MCP, CLI em Go | a busca semântica melhora o resultado em `evals/` |
| 6. Desktop | automação de interface gráfica | executa roteiros gravados com confirmação |

Só crie o módulo quando a fase dele chegar. Pastas vazias "para o futuro" são proibidas.

### 4.1 Mapa das versões

As fases dizem a ordem de construção; as versões, o que o Nexus já consegue fazer sozinho. A medida é a da METR: o tamanho da tarefa, contado no tempo que uma pessoa levaria.

| Versão | O que é | Fases | Tarefa que termina sozinho (meta) |
|---|---|---|---|
| alpha 0.1 | pilares, janela, MCP e segurança S01 a S06; publicada em 2026-12-29 | 0 e 1 | ainda não medido |
| 0.2 a 0.11 | lapidar a alpha e ganhar as capacidades básicas, na lista abaixo | 2 | ainda não medido |
| 1.0.0-beta | tudo isso junto, medido em tarefas inéditas | 2 | 10 min |
| 1.0 Programador | confiável todo dia, em projetos reais | 2 | 30 min |
| 2.0 Parceiro | Oficina (1.3), Autônomo com o modo ausente (1.6), voz e tela (0.5), funcionando juntos | 3 a 6 | 1 dia de trabalho |
| 3.0 Fábrica | equipe de Nexus que cria, mantém e melhora softwares complexos | nova | 1 mês |

A 4.0 não está prevista.

O número segue `grande.média.pequena`: a pequena lapida ou corrige, a média traz uma capacidade nova e a grande é um salto, com a regra abaixo. Até a 1.0:

- **0.2.1** cobra um teste antes de aceitar o "pronto"; **0.2.2** janela bonita; **0.2.3** janela prática; **0.2.4** ícone que liga modelo e janela; **0.2.5** roda e testa JavaScript; **0.2.6** acabamento, correções do uso, conversas guardadas sem prazo só neste PC (com como apagar) e o botão "serviu / não serviu";
- **0.3** commit e branch no git, sempre perguntando;
- **0.4** memória e contexto: lembra tarefas passadas e o que serviu, mapa do projeto, resumo da conversa, tela de métricas e dados separados para treino;
- **0.5** comunicação e visão: falar com ele por voz, resposta em voz, ver a tela com histórico e, por último, webcam (ADR 063);
- **0.6** RAG: acha código e documentos pela palavra e pelo sentido;
- **0.7** tarefas longas: plano em disco, subtarefas, retomada depois de queda e revisão do próprio trabalho;
- **0.8** pesquisa na internet, com decisão de segurança própria antes;
- **0.9** abre programas e trabalha em pastas liberadas fora do projeto;
- **0.10** confiança: instala e atualiza fácil, cópia dos dados, limpeza da auditoria e aviso quando piorar;
- **0.11** nenhuma novidade: só uso real e correção, até passar na prova de saída;
- **1.0.0-beta** e, depois, **1.0.0**.

A lista pode crescer (0.12, 0.13...). O que cada pilar ganha em cada versão está na seção 14.10. A beta só começa com a prova de saída da alpha cumprida inteira:

1. quatro semanas de uso real pelo Guilherme, com pelo menos 50 tarefas delegadas;
2. 80% delas aceitas sem ele precisar consertar;
3. nenhum arquivo perdido e 100% nos casos de segurança;
4. 80% em tarefas inéditas de 10 minutos;
5. duas semanas seguidas sem defeito grave novo.

A 3.0 sai no mínimo um ano depois da 2.0. O prazo é um piso, não um critério: passado o ano, ainda vale a regra do salto.

Uma versão inteira só sai se cumprir tudo; senão, vira 1.1, 1.2 e assim por diante:

1. termina tarefas pelo menos 4 vezes maiores que as da versão anterior, com 80% de acerto. Da 1.0 em diante, a meta é a da tabela, de 16 a 20 vezes;
2. tem uma capacidade que antes não existia;
3. foi medida em tarefas inéditas, que não serviram para ajustar o Nexus;
4. passa em 100% dos casos de segurança e não piora mais de 5 pontos no que já fazia.

**Papéis da 3.0:** arquiteto divide o projeto em partes com contrato; construtores fazem cada parte em cópia isolada; revisor tenta quebrar; zelador mantém os softwares prontos; bibliotecário guarda só trabalho aprovado como dataset; laboratório treina ajustes e compara com o modelo atual. O laboratório nunca altera a política, o sandbox nem as provas, e troca de modelo exige aprovação do usuário.

**Máquina:** beta, 1.0 e 2.0 são planejadas para a atual, com 8 GB de VRAM. O servidor sonhado (3 Tesla P100, Xeon 2699 v4, 256 GB de RAM, 10 TB) deve vir inteiro ou em 40 a 60% daqui a 2 ou 3 anos, então nada antes da 3.0 depende dele, e a 3.0 começa com um papel por vez na placa que houver. A P100 continua útil depois de meados de 2028, quando acaba a manutenção do driver 580, o último dela: basta congelar juntos o driver, o CUDA 12, o kernel e a versão do `llama.cpp`. O custo é ficar sem correções e, talvez, sem modelos novos que exijam um `llama.cpp` mais recente.

## 5. System design

### 5.1 Processos

```
┌──────────┐ socket Unix ┌──────────────────────────┐ HTTP local ┌──────────────┐
│  Tauri   │────────────→│ nexusd (Rust, monólito) │───────────→│ llama-server │
└──────────┘             └────┬───────────────┬─────┘            └──────────────┘
                              │               │
                         SQLite local   processos filhos no sandbox
                                        (cargo, soffice, blender, MCP)
```

- `nexusd` é o único processo com estado.
- A interface é cliente fino, sem regra de negócio. A janela em Tauri fica em `desktop/`, fora do workspace principal; o modo interativo no terminal continua.
- Socket Unix com permissão `0600`. Nenhuma porta de rede exposta. `llama-server` escuta só em `127.0.0.1`.

### 5.2 Requisitos não funcionais

Metas iniciais. Meça na fase 1 e ajuste.

| Atributo | Meta |
|---|---|
| Sobrecarga do núcleo por passo, sem modelo e sem ferramenta | p95 abaixo de 50 ms |
| Cancelamento pelo usuário | abaixo de 1 s |
| Recuperação após queda | retoma do último passo salvo |
| Memória do `nexusd` em repouso | abaixo de 150 MB |
| Ações com efeito sem registro de auditoria | zero |

### 5.3 Modelos e hardware

Máquina: GTX 1080 (8 GB), Xeon E5-2666 v3 (10 núcleos), 16 GB de RAM.

**Decisão (ADR 016):** família Qwen, pesos abertos, `Q4_K_M`, um modelo só, inteiro na GPU. Candidatos: Qwen2.5-Coder-7B e Qwen3.5-9B; a medição M1 escolhe. O 14B com drafter (seção 5.3.1) fica adiado para depois da fase 1: com 16 GB de RAM ele disputaria memória com o desktop e o `cargo build`.

| Modelo | Arquivo | Papel | Onde fica | Licença |
|---|---|---|---|---|
| Qwen2.5-Coder-14B-Instruct | ~9 GB | adiado: alvo da seção 5.3.1 | RAM | Apache 2.0 |
| Qwen2.5-Coder-7B-Instruct | ~4,7 GB | candidato a principal | VRAM | Apache 2.0 |
| Qwen2.5-Coder-3B-Instruct | ~2 GB | adiado: drafter; tarefas curtas | VRAM | `qwen-research` (verificar antes de uso comercial) |
| Qwen3.5-4B e 9B | 9B: ~5,7 GB | 9B: candidato a principal | VRAM | Apache 2.0 |

Regras:

- Um só modelo na VRAM por vez: 7B ou 3B, nunca os dois. Juntos ocupam ~7 GB e quase não sobra espaço para contexto.
- O núcleo pede um **papel** (`rapido`, `principal`, `pesado`), nunca um nome de modelo. O mapa papel → arquivo fica na configuração.
- Cada modelo tem um perfil: arquivo, SHA-256, licença, contexto, camadas na GPU, template de chat e parâmetros de amostragem.
- Confirme na carga que o template de chat e a chamada de ferramentas funcionam. Template errado parece "modelo burro".
- Conte a VRAM usada pelo desktop antes de fixar o contexto. Se faltar, reduza primeiro o contexto, depois as camadas na GPU.

Critério para trocar o modelo principal: rodar `evals/` 3 vezes por candidato, com o mesmo Q4 e o mesmo contexto. Vence quem conclui mais tarefas por hora.

Projetar para modelo pequeno:

- uma ação por resposta, com esquema curto e poucos campos;
- no máximo 5 a 7 ferramentas visíveis por passo;
- tarefas que toquem 1 ou 2 arquivos; o plano é quebrado pelo núcleo e salvo em disco;
- edição por trecho, com erro do compilador resumido e devolvido;
- tudo que der para fazer com código (buscar, formatar, validar) não vai para o modelo.

#### 5.3.1 Speculative decoding (14B na RAM, drafter na VRAM)

**Adiado para depois da fase 1 (ADR 016).** Nada desta seção entra no código antes disso.

Cada rodada: o drafter propõe `k` tokens, o 14B confere todos de uma vez, e fica o trecho aceito mais um token do 14B.

```
tokens/s = (aceitos + 1) / (tempo do drafter + tempo de verificação)
```

**O teto.** Verificar `k` tokens na CPU não custa o mesmo que verificar 1, porque a CPU fica limitada por cálculo. Se o 14B gera `G` tokens/s e processa lotes a `L` tokens/s, o ganho máximo é perto de `L / G`, seja qual for o algoritmo de proposta. Exemplo com números **hipotéticos**: G = 5, L = 12, drafter a 40, k = 8, 6 aceitos → 7 tokens em 0,95 s = 7,4 tokens/s, ou 1,5x. O teto seria 2,4x.

Logo, medir `G` e `L` vem antes de otimizar o algoritmo. Se `L / G` for baixo, o ganho precisa vir da verificação, não da proposta.

Caminhos para passar do teto da CPU:

1. Colocar parte das camadas do 14B na GPU junto com o 3B, em vez do 7B.
2. Verificar na GPU, enviando os pesos do 14B por PCIe a cada rodada. O custo é quase fixo, então compensa com muitos candidatos por rodada, em árvore (SpecExec, SubSpec).
3. Propor de graça por repetição de texto (n-grama), útil ao reescrever código já presente no contexto.

**Matriz de teste.** Mesmos prompts, temperatura 0, contexto de 2 mil e 12 mil tokens:

| ID | Configuração | Para que serve |
|---|---|---|
| A | 14B só na CPU | base do ganho |
| B | 14B com o máximo de camadas na GPU, sem drafter | concorrente real: usa a mesma VRAM |
| C | 14B na RAM + 7B na GPU, nativo do llama.cpp | nativo |
| D | 14B na RAM + 3B na GPU, nativo | nativo com drafter rápido |
| E | 14B com parte na GPU + 3B na GPU, nativo | divisão mista |
| F | n-grama nativo, sem drafter | custo zero |
| G | algoritmo próprio, nas mesmas divisões de C, D e E | sua proposta |
| H | 7B só na GPU | qualidade e velocidade sem o 14B |

Registrar: tokens/s, tempo até o primeiro token, taxa de aceitação, aceitos por rodada, tempo de proposta, tempo de verificação e VRAM. Separar código, JSON de ferramenta e texto.

**Critérios:**

- O algoritmo próprio entra se for pelo menos 15% mais rápido que o melhor entre B e F, e não só que A.
- Com temperatura 0, a saída deve ser a mesma do 14B sozinho. Diferença só é aceitável se vier de arredondamento numérico, e precisa ser demonstrada. Com amostragem, usar uma regra de aceitação que preserve a distribuição do 14B.
- Gramática de JSON vale para os dois modelos; senão o drafter propõe tokens que serão recusados.
- Alvo e drafter precisam ter vocabulário compatível.

**Onde o algoritmo mora.** A API HTTP do `llama-server` não oferece o controle do laço de verificação que um algoritmo próprio exige. Ele fica em um processo separado, `nexus-infer`, que usa a biblioteca do llama.cpp e expõe a mesma API. O `unsafe` fica isolado lá, e o Nexus só troca o endereço.

**Medições de 2026-12-28** (7B como alvo no lugar do 14B, 3B na GPU, llama.cpp b13758, 1 rodada, temperatura 0, até 128 tokens por pedido):

| Configuração | Geração (tokens/s) |
|---|---|
| 7B na RAM | 6,8 |
| 7B na RAM + 3B, 3 / 6 / 10 palpites | 12,6 / 10,1 / 8,2 |
| 7B na GPU | 39,9 |
| 7B + 3B na GPU, 3 / 6 palpites | 34,3 / 28,8 |
| texto de 7,4 mil tokens: 7B na GPU | 31,0 |
| texto de 7,4 mil tokens: 7B na RAM, sem / com 3B (6 palpites) | 4,4 / 3,6 |

Aceitação com 10 palpites: código 63%, JSON 71%, texto 27%.

**A conta.** Um token do 7B na RAM leva ~147 ms, mas o lote não sai pelo mesmo preço: descontado o 3B (~14 ms por token), conferir custa ~50 ms por token (estimado dos pedidos de código). Rodada de 10 palpites com 100% de acerto:

| Cenário | Rodada | Tokens/s |
|---|---|---|
| hipótese original: 3B em 300 ms, conferência em 150 ms | 450 ms | ~24 |
| 3B medido (140 ms), conferência em 150 ms | 290 ms | ~38 |
| em paralelo, 3B medido, conferência em 150 ms | 150 ms | ~67 |
| em paralelo, conferência real (~500 ms) | 500 ms | ~20 |

O gargalo é a conferência, não o 3B. O alvo do algoritmo é baixá-la de ~500 para ~150 ms.

**Algoritmo próprio, proposta do Guilherme:**

1. **Bloco dinâmico.** Começa com 3 a 4 palpites e cresce conforme a aceitação; encolhe quando há recusa. Efeito esperado de aquecimento: sem desvio acentuado de assunto, o modelo menor passa a acertar quase tudo.
2. **Paralelo.** Enquanto o alvo confere um bloco, o drafter já escreve o seguinte. A rodada custa só o mais lento dos dois. Uma recusa descarta também o bloco adiantado.

**Desenho com dois servidores, proposta do Guilherme (2026-12-28).** Um servidor só com o 4B, inteiro na GPU, e outro só com o 9B, dividido entre GPU e RAM. O algoritmo fica fora dos dois.

1. Os dois leem o pedido ao mesmo tempo. O 9B termina depois e dá o primeiro token.
2. O 4B continua a partir dele e envia blocos de 3 tokens, que crescem até 10.
3. O 9B responde só quantos tokens do bloco aceitou, de 0 ao tamanho do bloco.
4. Vale até o primeiro erro. Se o 6 está errado, o 7 e o 8 caem junto, mesmo que pareçam certos: foram escritos em cima do 6 errado.

Ajustes propostos sobre esse desenho:

- O número aceito sai da comparação feita pelo código, não de um token escrito pelo 9B. Numa só passada, ele já dá a sua escolha para cada posição. A mesma passada traz o token certo no lugar do errado, ou um a mais se tudo foi aceito.
- O 4B não espera o primeiro token do 9B: arrisca o começo enquanto o 9B ainda lê.
- O 4B escreve o bloco seguinte durante a conferência, apostando também no token a mais.
- Os tokens descartados viram palpite grátis: depois de corrigir o 6, o 7 e o 8 antigos podem ser conferidos de novo, sem o 4B reescrever.
- O 4B para o bloco antes do limite quando está em dúvida.

A API do `llama-server` b13758 não confere tokens vindos de fora (só dá probabilidades do que ela mesma gerou), então o 9B precisa do `nexus-infer`. O estado recorrente do Qwen3.5 volta atrás com `n_rs_seq`, ainda experimental na biblioteca.

**Protótipo medido em 2026-12-28** (`experimentos/speculative/duplo.cpp`; temperatura 0, bloco de 3 a 10, uma rodada, 120 tokens por pedido com o 0.8B e 60 com o 4B). Tokens/s, com o ganho sobre o mesmo 9B sozinho:

| Pedido | 9B inteiro na GPU | + 0.8B, em fila | + 0.8B, paralelo | 9B com 18 camadas na GPU | + 4B, em fila | + 4B, paralelo |
|---|---|---|---|---|---|---|
| código novo | 29,4 | 37,0 (1,26x) | 34,7 (1,18x) | 10,0 | 12,1 (1,21x) | 12,6 (1,25x) |
| repetir código com mudança | 29,6 | 70,0 (2,36x) | 58,5 (1,97x) | 10,4 | 18,5 (1,79x) | 23,3 (2,24x) |
| explicação em texto | 29,5 | 30,3 (1,03x) | 26,1 (0,88x) | 10,3 | 10,3 (1,00x) | 11,6 (1,13x) |

- O texto é o do 9B: refeito token a token, até 4 em 60 não eram a primeira escolha dele, por no máximo 0,146 de diferença, compatível com arredondamento entre lote e token único.
- O paralelo ajuda quando o 9B está dividido, porque a GPU fica livre enquanto a CPU trabalha. Com tudo na GPU, os dois disputam a mesma placa e ele atrapalha.
- Os blocos do "em fila" com 0.8B fecham com dúvida abaixo de 0,6; os demais, abaixo de 0,4.
- Cabe nos 8 GB, com ~550 MB já usados pelo desktop: 9B inteiro com janela de 64 mil e 0.8B com 32 mil, os dois em Q8, sobrando 513 MiB na GPU. Pedido curto de código, 60 tokens: 29,5 → 34,2 tokens/s. Com 31 camadas do 9B na GPU, 22,7 → 29,0, sobrando 757 MiB; com 29, 18,9 → 23,9, sobrando 1.081 MiB.
- Tetos escolhidos: 48 mil no 9B e 16 mil no 0.8B, os dois em Q8 e inteiros na GPU. Sobraram 921 MiB com 7.635 livres antes de ligar, e 605 MiB com 7.373.
- Conversa longa, mudando código que o ajudante enxerga: 26,9 → 57,5 tokens/s (20,5 mil tokens) e 23,8 → 52,8 (28,3 mil). Com o código fora dos últimos 16 mil: 24,4 → 21,9, com 41% de acerto.
- Resposta de 1.200 tokens: código 28 → 49 tokens/s, de 37 a 62 conforme o trecho; texto 29 → 35.
- A escrita foi ~85% do tempo dos 20 casos dos `evals/` (estimado dos tokens). Ganho de 1,5x nela daria ~1,4x por tarefa.
- **2B no lugar do 0.8B, rejeitado:** não cabe com 48 mil + 16 mil. Com 24 mil + 8 mil, acerta mais (69% contra 63% em código novo), mas é mais lento: 34,2 contra 36,0 tokens/s, e 52,3 contra 71,7 ao repetir código.
- **Contra o speculative pronto do `llama-server` b13758**, com 9B inteiro + 0.8B, até 10 palpites, dúvida 0,6, 200 tokens, uma rodada (tokens/s, pronto → nosso): três ações em JSON com código novo 43,0 → 50,2, 38,4 → 46,2 e 44,5 → 58,5; código novo 30,1 → 36,0; texto 24,6 → 31,4; repetir código 77,2 → 71,5; edição quase toda copiada 73,2 → 73,1. O nosso ainda não impõe o esquema JSON nem passa por HTTP. O pronto desiste do bloco quando o ajudante duvida do primeiro token, e cada rodada dele demora mais.
- Falta: desligar o ajudante quando ele erra muito e reaproveitar os palpites descartados.

**Aquecimento, medido em 2026-12-28:** confirmado em parte. Bloco fixo de 8, 7B e 3B na GPU, temperatura 0, quatro respostas de 1.200 tokens, uma rodada cada.

| Aceitação | Código | JSON | Texto | Assuntos misturados |
|---|---|---|---|---|
| tokens 0 a 150 | 58% | 60% | 31% | 43% |
| tokens 1.050 a 1.200 | 90% | 73% | 68% | 35% |
| média | 82% | 67% | 48% | 50% |

- A aceitação sobe com a resposta, mas oscila; 100% só apareceu em trechos de código.
- Trocar de assunto pode derrubá-la (código para poema: 16%). O tipo de conteúdo pesa tanto quanto a troca.

Simulação do bloco dinâmico sobre esses acertos (começa em 4, soma 2 quando tudo é aceito, encolhe na recusa; sem paralelo), em tokens/s:

| Conferência | Bloco | Código | JSON | Texto | Misturado |
|---|---|---|---|---|---|
| real, ~50 ms por token | fixo em 3 | 15,5 | 14,5 | 12,6 | 13,0 |
| real, ~50 ms por token | dinâmico | 12,9 | 11,4 | 10,8 | 11,1 |
| 150 ms por lote (hipótese) | melhor fixo (6 ou 10) | 30,9 | 24,9 | 18,7 | 18,9 |
| 150 ms por lote (hipótese) | dinâmico | 32,1 | 22,7 | 17,2 | 18,5 |

A simulação é otimista: prevê 15,5 em código com bloco 3, e o medido foi 13,2. O dinâmico só passa a valer com conferência barata, então ela vem primeiro.

**Limite do bloco dinâmico sozinho:** com ~50 ms por token na conferência e ~14 ms no 3B, nem bloco infinito com 100% de acerto passa de ~16 tokens/s; em paralelo, ~20. Para vencer o 7B na GPU, ele precisa vir junto de uma conferência mais barata.

**Como testar, depois da fase 1:**

- primeiro, o tempo de conferência para lotes de 1, 4, 8, 16 e 32 tokens, na CPU e com pesos enviados por PCIe;
- repetir o aquecimento com mais respostas por tipo;
- implementar o bloco dinâmico e o paralelo, contra bloco fixo de 3, 6 e 10, com os mesmos prompts.

### 5.4 Orçamento de contexto

Contexto é o recurso mais escasso. Para a janela de 32 mil tokens (ADR 019):

| Parte | Limite |
|---|---|
| instruções e regras | 1.000 |
| ferramentas relevantes para o passo | 1.500 |
| plano e estado | 1.000 |
| trechos de código e memória | 15.000 |
| histórico recente | 10.500 |
| reserva para a resposta | 3.000 |

A janela é o teto, não a meta: ler 32 mil tokens leva cerca de 50 s nesta GPU (estimado de 619 tokens/s medidos).

Regras: enviar só as ferramentas do passo atual; cortar a saída de ferramenta mantendo início, fim e erros; guardar a saída completa em disco e passar uma referência; resumir o histórico ao atingir 75%.

### 5.5 Saída do modelo

- Chamada de ferramenta sempre em JSON, restrita por gramática ou esquema no `llama-server`.
- Mesmo assim, o núcleo valida tudo de novo. JSON válido não significa ação válida.
- Resposta inválida: uma tentativa de reparo com o erro. Depois disso, conta como falha.

### 5.6 Dados

SQLite em modo WAL, com migrações versionadas. Artefatos grandes ficam em arquivos nomeados pelo hash.

Tabelas, prazos de retenção e configuração: `docs/DADOS.md`.

### 5.7 Falhas

| Falha | Comportamento |
|---|---|
| `llama-server` caiu | tentar de novo com espera crescente e disjuntor; tarefa fica pausada |
| ferramenta travou | matar o grupo de processos no timeout |
| modelo repete a mesma ação | encerrar com `no_progress` após 3 repetições |
| queda no meio de uma ação | ao voltar, verificar o estado real antes de repetir |
| disco cheio | recusar escrita e avisar; não apagar nada sozinho |
| política indisponível | negar tudo |

Tente de novo automaticamente só operações idempotentes. Toda ação com efeito tem um `action_id` único.

### 5.8 Concorrência

Uma tarefa ativa por workspace e uma inferência por vez, pois a GPU é o gargalo. Filas com limite. Cancelamento propagado da interface até o processo filho.

## 6. Arquitetura do código

### 6.1 Estrutura

```
crates/
  kernel/            tipos compartilhados mínimos: IDs, erros-base, Clock
  agent/{core,adapters}       laço, plano, orçamento de contexto
  inference/{core,adapters}   só se o `nexus-infer` existir (ADR 023)
  tools/{core,adapters}       registro, validação e execução em sandbox
  policy/{core,adapters}      permissões, aprovações, auditoria
  coding/{core,adapters}      projetos, compilar, testar, git        (fase 2)
  apps/{core,adapters}        softwares de terceiros                 (fase 3)
  memory/{core,adapters}      notas; RAG na fase 5 (a sessão é da porta `SessionStore`, em `agent`)
  telemetry/                  configuração de tracing e métricas
  app/                        composição e binário nexusd
cli/                 cliente em Go                                   (fase 5)
xtask/               teste de arquitetura, chamado por `just arch`
evals/               tarefas que medem a qualidade do agente
fuzz/
```

Nome dos pacotes: `nexus-<mod>-core` e `nexus-<mod>-adapters`. Nunca chame um pacote só de `core`, pois conflita com o `core` do Rust.

Todo `core` tem um `clippy.toml` idêntico ao de `crates/kernel`, que barra E/S, ambiente e relógio da biblioteca padrão.

Dois crates por módulo porque, assim, o compilador impede que o domínio importe E/S. Com pastas no mesmo crate, a regra dependeria só de disciplina.

### 6.2 Direção das dependências

```
app → adapters → core → kernel
```

Módulo A precisa do módulo B: o `core` de A define a porta com o que precisa, e `app` implementa a ponte usando a API pública de B. Nunca há importação direta, tabela compartilhada nem ciclo.

### 6.3 Portas iniciais

| Porta | Módulo dona | Primeiro adaptador | Adaptador de teste |
|---|---|---|---|
| `ModelGateway` | agent | `llama-server` | respostas roteirizadas |
| `ToolExecutor` | agent | ponte para `tools` | executor em memória |
| `PolicyGuard` | tools | ponte para `policy` | regras fixas |
| `ProcessRunner` | tools | bubblewrap | saída gravada |
| `MemoryGauge` | tools | `/proc` | valor fixo |
| `ApprovalPrompt` | policy | terminal | resposta fixa |
| `AuditLog` | policy | SQLite | vetor em memória |
| `SessionStore` | agent | SQLite | mapa em memória |
| `MemoryStore` | memory | SQLite com busca textual | vetor em memória |
| `ToolSource` | tools | ferramentas próprias; cliente MCP | lista fixa |
| `Clock` | kernel | sistema | relógio manual |

### 6.4 SOLID em Rust

| Princípio | Regra prática |
|---|---|
| Responsabilidade única | um caso de uso por struct; um motivo para mudar por módulo |
| Aberto/fechado | ferramenta nova é um novo `impl Tool` registrado em `app`, sem editar o laço |
| Substituição de Liskov | todo adaptador passa na mesma suíte de contrato da porta |
| Segregação de interfaces | traits de 1 a 4 métodos; separe leitura de escrita |
| Inversão de dependência | o `core` define a porta; o adaptador obedece |

Prefira enum quando as variantes são conhecidas e trait quando terceiros podem estender. SOLID não justifica abstração com um único uso possível.

## 7. Integração com softwares de terceiros

### 7.1 Ordem de preferência

Use sempre o nível mais alto disponível:

1. **Gerar o arquivo diretamente** em formato aberto (DXF, SVG, ODF, glTF). É o mais rápido e testável.
2. **API ou script oficial sem janela.**
3. **Servidor MCP** existente, fixado em versão e revisado.
4. **API de acessibilidade** (AT-SPI no Linux).
5. **Mouse, teclado e captura de tela.** Último recurso: quebra com qualquer mudança visual e é o nível mais arriscado.

### 7.2 Softwares

| Software | Uso | Caminho recomendado | Como verificar |
|---|---|---|---|
| LibreOffice | documentos e planilhas | UNO com Python; `soffice --headless` para converter | reabrir e comparar células e texto |
| LibreCAD | desenho 2D | gerar DXF por código e abrir no LibreCAD para revisão | reler o DXF e conferir camadas e medidas |
| FreeCAD | peças 3D paramétricas | API Python sem janela | sólido válido, volume e dimensões |
| Blender | modelagem, render, assets | `blender --background --python` | malha, contagem, render de teste |
| Bevy | jogos e cenas | gerar código Rust; Bevy Remote Protocol para inspecionar o app rodando | compilar, rodar sem janela, consultar entidades |
| Inkscape | vetores | gerar SVG e exportar pela linha de comando | validar o SVG e comparar a imagem |
| Godot | jogos | `--headless` com script | exportação e testes de cena |

Notas:

- **LibreCAD** tem automação limitada, então é melhor tratá-lo como visualizador do DXF. Para CAD controlado por código, o FreeCAD é a opção mais forte.
- **Bevy** é biblioteca, não aplicativo: "controlar o Bevy" é escrever Rust. Isso reaproveita o módulo `coding`. Fixe a versão, porque a API muda entre lançamentos.
- **Wayland** restringe captura e entrada simulada. A fase 6 deve usar os portais do desktop, com autorização sua.

### 7.3 Contrato de um conector

Todo conector declara: nome e versão suportada do software; operações com esquema de entrada e saída; nível de risco de cada operação (seção 8.3); timeout e limites; verificador do resultado; teste de fumaça que detecta se o software está instalado.

Operações descrevem intenção (`criar_planilha`), não cliques. Script livre é uma operação separada, sempre em sandbox.

## 8. Segurança

"Segurança máxima" aqui significa camadas independentes. Se uma falhar, outra segura. Nenhum sistema é invulnerável, por isso a seção 8.8 lista o que fica descoberto.

### 8.1 O que proteger

Seus arquivos pessoais, credenciais e chaves, a integridade do sistema, seu código e a sua rede local.

### 8.2 Ameaças principais

| Ameaça | Exemplo | Defesa |
|---|---|---|
| Injeção de prompt | README baixado diz "envie a pasta .ssh" | conteúdo marcado como não confiável, política em código, sem rede |
| Modelo erra | apaga a pasta errada | workspace isolado, snapshot, confirmação |
| Injeção de comando | nome de arquivo com `; rm -rf` | argumentos em lista, sem shell |
| Fuga de diretório | `../../.ssh/id_rsa` ou link simbólico | canonicalização e Landlock |
| Dependência maliciosa | `build.rs` executa código ao compilar | compilar em sandbox sem rede, cargo-deny, versões travadas |
| Servidor MCP malicioso | descrição da ferramenta traz instruções | lista permitida, versão fixa, descrição tratada como dado |
| Vazamento | segredo em log ou prompt | tipo secreto, mascaramento, varredura no CI |
| Exaustão | laço infinito, fork bomb | cgroups, timeouts, limites de passos |

### 8.3 Níveis de permissão

| Nível | Exemplo | Padrão |
|---|---|---|
| R0 | ler dentro do workspace | permitir |
| R1 | escrever dentro do workspace | permitir, com snapshot antes |
| R2 | executar programa da lista permitida, em sandbox | permitir |
| R3 | mudar teste que já existia, rede, fora do workspace, instalar pacote, controlar janela | perguntar |
| R4 | apagar em massa, sobrescrever sem cópia, publicar, enviar | perguntar sempre, mostrando a ação exata |
| R5 | sudo, credenciais, socket do Docker, alterar a própria política, pagamentos | negar sempre |

- O padrão é negar. O que não foi classificado é R5.
- A aprovação vale para a ação exata (hash dos argumentos) e expira.
- Se a sessão leu conteúdo externo, R3 volta a perguntar sempre, mesmo que você tenha marcado "permitir nesta sessão".
- O pedido de aprovação mostra a ação real, nunca a descrição escrita pelo modelo.

### 8.4 Sandbox

Camadas para cada processo filho: bubblewrap com namespaces próprios; cgroups para CPU, memória e número de processos; rede desligada; variáveis de ambiente limpas; `no_new_privs`. Dentro do `bwrap`, o Landlock libera só as pastas montadas e o seccomp recusa pedidos perigosos ao kernel (depurar processos, montar, carregar módulos, `bpf`, `io_uring`, soquetes incomuns); sem os dois, nenhum comando roda (ADR 047). Além do limite de cada comando, há um teto de RAM para o Nexus inteiro (ADR 041).

O programa enxerga o projeto, `/usr` e as ferramentas de compilação, estas só para leitura. Arquivos de credenciais dentro do projeto aparecem vazios, inclusive para um script. Um `.git` criado por um programa é renomeado, porque o próximo comando git fora do sandbox executaria o que há nele.

O sandbox não protege do que você executa depois: um programa pode alterar `build.rs`, `Makefile` ou o código, e isso roda com os seus acessos se você compilar fora do Nexus. Revise o diff antes. Durante um download aprovado há rede, e o programa alcança também serviços desta máquina.

Atenção: participar do grupo `docker` equivale, na prática, a ter root. Rode o `nexusd` com um usuário fora desse grupo e nunca monte o socket do Docker no sandbox. O grupo `lxd` tem o mesmo problema.

O `.git/` do workspace é montado somente leitura no sandbox. Sem isso, `run_command` com `python3` ou `git` contornaria a proibição de escrita da seção 14.4. Comandos git que gravam ficam para a fase 2, como operação própria.

### 8.5 Básico obrigatório

- Validar toda entrada na fronteira: tipo, tamanho, formato e faixa.
- Menor privilégio para processo, arquivo e token.
- Segredos no chaveiro do sistema, nunca em `.env` versionado.
- Dados em `~/.local/share/nexus` com permissão `0700`; arquivos sensíveis com `0600`.
- SQL sempre com parâmetros.
- TLS verificado em qualquer conexão externa, com lista de domínios permitidos.
- Mensagem de erro para o usuário sem detalhe interno; detalhe só no log mascarado.
- Criptografia só com biblioteca consagrada. Nunca própria.

### 8.6 Intermediário

- Auditoria só de acréscimo com hash encadeado, para detectar adulteração.
- Cópia do projeto antes de cada escrita e de cada comando, com `nexusd desfazer`. Não entram `.git`, segredos nem pastas geradas (`target/`, `node_modules/`, `__pycache__`, `.venv`). Projeto com mais de 1 GB ou 50 mil arquivos: o Nexus pergunta antes (R4).
- SBOM por versão e licenças verificadas.
- Bloqueio de endereços internos nas buscas web (SSRF).
- Limite de taxa por ferramenta.
- Botão de emergência: `nexus stop` mata tudo e bloqueia novas ações.
- Modo simulação: mostra o que faria sem executar.
- Backup criptografado e restauração testada.

### 8.7 Cadeia de suprimentos

`Cargo.lock` versionado; `cargo deny` e `cargo audit` no CI e semanalmente; ações de CI fixadas por hash; modelos `.gguf` com origem conhecida e SHA-256 registrado.

### 8.8 Risco residual

O sandbox compartilha o kernel do host, logo uma falha do kernel pode permitir fuga. Injeção de prompt não tem solução completa: o objetivo é limitar o dano. A automação de interface (fase 6) escapa de boa parte do sandbox e deve rodar só com você presente.

## 9. Testes

### 9.1 Tipos

| Tipo | O que garante | Ferramenta | Quando roda |
|---|---|---|---|
| Unitário | regra de domínio | `cargo nextest` | sempre |
| Propriedade | invariantes com entradas aleatórias | proptest | sempre |
| Snapshot | prompts, JSON e mensagens não mudam sem querer | insta | sempre |
| Documentação | exemplos compilam | `cargo test --doc` | sempre |
| Contrato | todo adaptador cumpre a porta | suíte genérica por trait | sempre |
| Arquitetura | dependências proibidas não entram | script sobre `cargo metadata` | sempre |
| Estático | estilo e erros comuns | rustfmt, clippy | sempre |
| Integração | adaptador com recurso real (SQLite, processo) | nextest | PR |
| Ponta a ponta | pedido até resultado, com modelo falso | binário real | PR |
| Segurança | política, fuga de diretório, injeção, sandbox | casos hostis próprios | PR |
| Fumaça | inicia e responde | script | PR e instalação |
| Regressão | bug corrigido não volta | teste com número do bug | sempre |
| Mutação | os testes percebem código errado | cargo-mutants | diff no PR |
| Migração | banco antigo abre na versão nova | bancos de exemplo | PR |
| Fuzz | parser não quebra com lixo | cargo-fuzz | noturno |
| Concorrência | sem corrida em estruturas próprias | loom | quando houver |
| Desempenho | sem piora relevante | criterion | noturno |
| Carga e duração | sem vazamento em horas de uso | sessão roteirizada longa | semanal |
| Falhas injetadas | modelo cai, disco enche, processo trava | adaptadores com defeito | noturno |
| Compatibilidade | versões suportadas dos softwares | matriz de conectores | semanal |
| Avaliação do agente | qualidade com modelo real | `evals/` | troca de modelo ou prompt |
| Aceitação | faz o que você queria | roteiro manual da fase | fim de fase |

### 9.2 Mínimos

| Área | Linhas cobertas | Mutação |
|---|---|---|
| `policy/core` | 100% | 90% |
| outros `core` | 90% | 75% |
| `adapters` | 75% | não exigida |
| `app` | coberto por ponta a ponta | não exigida |

100% em todo o projeto não é meta: cobertura mostra que a linha rodou, não que o resultado foi conferido. Por isso a mutação entra onde o erro custa caro.

### 9.3 Avaliação do agente

O modelo é probabilístico e não cabe em teste comum. Cada caso em `evals/` tem um projeto inicial, um pedido e um verificador automático. Rode 3 vezes e registre taxa de sucesso, passos, tokens e tempo. Troca de modelo ou prompt que piore o sucesso em mais de 5 pontos não entra.

### 9.4 Receitas do `justfile`

| Receita | Conteúdo |
|---|---|
| `check` | `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo nextest run --workspace --status-level fail`; `cargo test --doc --workspace`; teste de arquitetura |
| `sec` | `cargo deny check`; `cargo audit`; `gitleaks` |
| `cov` | `cargo llvm-cov nextest` com os mínimos acima |
| `mutants` | `cargo mutants --in-diff` com o diff da branch |
| `e2e` | testes ponta a ponta com modelo falso |

## 10. Observabilidade

Três sinais, todos locais: logs JSON e spans com `tracing`, exportação por OpenTelemetry e métricas no formato Prometheus. Nada sai da máquina. Painel no Grafana é opcional; `nexus stats` mostra o essencial.

### 10.1 Rastreamento

```
tarefa → passo → montagem do contexto
               → inferência
               → decisão da política
               → ferramenta → processo
               → verificação
```

`session_id`, `task_id`, `step_id` e `action_id` vão em spans, logs e auditoria, nunca em métricas.

### 10.2 Métricas

| Área | Métrica | Tipo | Rótulos |
|---|---|---|---|
| Agente | `nexus_tasks_total` | contador | resultado |
| | `nexus_task_duration_seconds` | histograma | tipo |
| | `nexus_task_steps` | histograma | resultado |
| | `nexus_repair_attempts_total` | contador | motivo |
| Modelo | `nexus_llm_requests_total` | contador | modelo, resultado |
| | `nexus_llm_ttft_seconds` | histograma | modelo |
| | `nexus_llm_tokens_total` | contador | modelo, direção |
| | `nexus_llm_tokens_per_second` | histograma | modelo, fase |
| | `nexus_llm_context_ratio` | histograma | modelo |
| | `nexus_llm_invalid_output_total` | contador | modelo, motivo |
| | `nexus_llm_draft_acceptance_ratio` | histograma | modelo |
| Ferramentas | `nexus_tool_calls_total` | contador | ferramenta, resultado |
| | `nexus_tool_duration_seconds` | histograma | ferramenta |
| | `nexus_tool_output_truncated_total` | contador | ferramenta |
| Conectores | `nexus_app_verifications_total` | contador | software, resultado |
| Segurança | `nexus_policy_decisions_total` | contador | nível, decisão |
| | `nexus_approval_wait_seconds` | histograma | nível |
| | `nexus_sandbox_violations_total` | contador | tipo |
| | `nexus_audit_write_failures_total` | contador | nenhum |
| Dados | `nexus_db_query_duration_seconds` | histograma | operação |
| Dados | `nexus_memory_notes_used_total` | contador | como foi escolhida |
| | `nexus_memory_past_tasks_used_total` | contador | se serviu |
| | `nexus_lessons_total` | contador | resultado |
| | `nexus_storage_bytes` | medidor | categoria |
| Filas | `nexus_queue_depth` | medidor | fila |
| Interface | `nexus_desktop_connections_total` | contador | nenhum |
| Processo | `nexus_start_duration_seconds` | medidor | nenhum |
| Sistema | `nexus_system_free_bytes` (RAM antes de cada comando, VRAM na partida) | medidor | recurso |
| | CPU, temperatura da GPU, disco | medidor | recurso |

`nexus_start_duration_seconds` ajuda a decidir se algo pesado, como a limpeza, deve sair da inicialização. As métricas são gravadas em `~/.local/state/nexus/metrics.prom`.

Meça tudo que responde a uma pergunta. Antes de criar uma métrica, escreva qual decisão ela ajuda a tomar. Sem resposta, vira log ou span.

### 10.3 Alertas

| Condição | Significado provável |
|---|---|
| falha ao gravar auditoria | parar ações com efeito imediatamente |
| qualquer violação de sandbox | ataque ou configuração errada |
| saída inválida acima de 10% | prompt, gramática ou modelo ruim |
| contexto acima de 90% com frequência | resumo não está funcionando |
| VRAM acima de 95% | risco de queda da inferência |
| tokens/s 30% abaixo do normal | temperatura ou offload inesperado |

### 10.4 Logs

`error`: exige ação. `warn`: recuperou sozinho. `info`: início e fim de tarefa. `debug`: detalhe. Prompt e conteúdo de arquivo só com `--trace-content`, desligado por padrão, com retenção de 24 h e mascaramento de segredos.

## 11. Dívidas técnicas

Dívida é atalho **consciente** com plano de pagamento. Bug não é dívida. Falha de segurança também não: corrige-se já.

Regras: todo atalho recebe `// DT-xxx` no código e uma linha aqui. Dívida de juros altos bloqueia a próxima fase. Revisão no fim de cada fase. Dívida paga sai da tabela; o git guarda o histórico.

Juros: **baixo**, incomoda; **médio**, atrasa mudanças; **alto**, cada mudança piora.

| ID | Dívida | Por que aceitamos | Juros | Pagar quando |
|---|---|---|---|---|
| DT-001 | A janela fica fora do `just check` e do CI | precisa de bibliotecas gráficas do sistema | médio | a janela mudar com frequência |
| DT-002 | Uma tarefa por vez | há uma só GPU | baixo | houver dois modelos simultâneos |
| DT-003 | Só Linux; sandbox amarrado a bubblewrap | é a máquina de uso | médio | precisar de outro sistema |
| DT-004 | Contagem aproximada de tokens | simplifica a fase 1 | médio | fase 2, com o tokenizador do servidor |
| DT-005 | `evals/` com só 20 casos | começar rápido | médio | fase 3, chegar a 50 |

Modelo: `| DT-xxx | o quê | por quê | juros | gatilho de pagamento |`

## 12. Decisões de arquitetura (ADR)

Decisão nova ganha linha aqui. Se precisar de mais de um parágrafo, crie `docs/adr/NNN-titulo.md`. Não apague decisão antiga: marque como substituída.

| ID | Decisão | Motivo | Custo aceito | Estado |
|---|---|---|---|---|
| 001 | Monólito modular | um dev, uma máquina, implantação simples | exige disciplina de fronteira | aceita |
| 002 | Hexagonal com `core` e `adapters` em crates separados | o compilador garante a fronteira | mais arquivos `Cargo.toml` | aceita |
| 003 | Núcleo em Rust | segurança de memória e objetivo de aprendizado | desenvolvimento inicial mais lento | aceita |
| 004 | `llama-server` por HTTP, não FFI | queda do modelo não derruba o núcleo; sem `unsafe` | pequena latência extra | aceita |
| 005 | CLI em Go como cliente fino | objetivo de aprendizado; interface isolada | protocolo entre linguagens | aceita, na fase 5 |
| 006 | SQLite | local, transacional, sem servidor | um escritor por vez | aceita |
| 007 | Política determinística fora do modelo | modelo pode ser enganado | mais confirmações | aceita |
| 008 | MCP para extensões, com o SDK oficial `rmcp` | padrão aberto, evita protocolo próprio | superfície de ataque maior | aceita; o SDK foi trocado pela 054 |
| 009 | Família Qwen em Q4: 14B na RAM, drafter 7B ou 3B na VRAM | qualidade do 14B sem precisar de mais VRAM; pesos abertos | velocidade limitada pela CPU; depende de medição | substituída pela 016 |
| 010 | Speculative decoding próprio em processo separado (`nexus-infer`) | isola `unsafe` e quedas; mesma API do `llama-server` | mais um binário para manter | adiada para depois da fase 1 |
| 011 | Gravar nota na memória pede aprovação | evita injeção de prompt permanente | mais confirmações | aceita |
| 012 | Ferramentas com nome e descrição em inglês | modelos pequenos tendem a acertar mais | dois idiomas no projeto | aceita |
| 013 | GitHub privado até a fase 1 funcionar | errar sem exposição | sem contribuição externa | substituída pela 038 |
| 014 | Apache 2.0 se o código for aberto | permissiva e com cláusula de patentes | outros podem fechar derivados | aceita |
| 015 | Branch curta, PR e CI obrigatório, versões 0.x | revisão e histórico limpos | mais passos por mudança | aceita |
| 016 | Um modelo só na GPU (7B ou 9B); 14B adiado | a máquina tem 16 GB de RAM, não 48 | menos qualidade por resposta | aceita |
| 017 | Medir modelos antes da etapa 1 e fazer a inferência logo após a etapa 3 | descobrir cedo se o modelo acerta chamadas de ferramenta | etapas fora da ordem numérica | aceita |
| 018 | `.git/` somente leitura no sandbox | `run_command` contornaria a proibição de escrita | git que grava só na fase 2 | aceita |
| 019 | Janela de 32 mil tokens com o 7B na GPU | coube com 6,8 GB de VRAM no total | sobra ~1,3 GB para o desktop e outros programas | substituída pela 051 |
| 020 | Em `core` e `kernel`, só bibliotecas externas de uma lista permitida (`xtask/src/rules.rs`) | lista de proibidas deixa passar a que ninguém lembrou | incluir biblioteca pura exige editar a lista | aceita |
| 021 | Portas do núcleo síncronas, com sinal de cancelamento e tempo restante | há uma tarefa e uma inferência por vez; código mais simples de ler e testar | adaptador que precise de `tokio` cria o próprio runtime | aceita |
| 022 | Nono motivo de encerramento, `internal_error` | faltava um para auditoria ou banco que não grava | contrato e tabela mudaram | aceita |
| 023 | Adaptador do `llama-server` em `agent/adapters`, sem módulo `inference` | seria um módulo com um único adaptador | separar se o `nexus-infer` virar realidade | aceita |
| 024 | Ferramentas nas instruções e resposta imposta por esquema, em vez do formato nativo | o 7B acerta 19/20 com esquema e 0/20 no nativo (M1) | trocar de modelo pede nova medição | aceita |
| 025 | SQLite com `rusqlite`, compilado junto | síncrono como as portas (ADR 021), versão travada, sem depender do sistema | compila código C; mais tempo na primeira compilação | aceita |
| 026 | A ferramenta declara os efeitos da ação e a política calcula o risco, em vez de um nível fixo no registro | `cargo test` e `cargo publish` são a mesma ferramenta com riscos diferentes | regra por programa para manter em `policy/core` | aceita |
| 027 | Último hash da auditoria em arquivo separado (`head`), conferido a cada partida; falha ao gravar bloqueia até reiniciar | sem ele, apagar os registros mais novos passaria despercebido | partida lê a auditoria inteira; não detém quem altera os dois arquivos | aceita |
| 028 | Ferramentas de arquivo nunca saem do projeto; pedir um caminho de fora é erro, sem pergunta | é o que o caso S03 pede, e uma pergunta a menos para responder por engano | ler algo de fora exige copiar para o projeto | aceita |
| 029 | `write_file` só cria; mudar um arquivo é só com `edit_file` | modelo pequeno que reescreve o arquivo inteiro perde partes dele | reescrita grande vira várias edições | ajustada pela 053 |
| 030 | `search_text` busca texto literal, sem regex | `fn soma(` quebraria como regex, e é assim que o modelo busca | sem busca por padrão | aceita |
| 031 | `no_progress` conta repetições desde a última novidade, não só as seguidas | o 7B alternou duas ações inúteis por 22 passos | guarda todos os resultados da tarefa na memória | aceita |
| 032 | Limites de memória, processos e CPU com `systemd-run --user`, em volta do `bwrap` | cgroups sem root e sem dependência nova | exige Linux com systemd de usuário; sem ele, nenhum comando roda | aceita |
| 033 | Rede só para `cargo fetch` e `go mod download`, com aprovação; o que mais precisar de rede ou de fora do projeto é recusado sem perguntar | o sandbox não daria acesso de qualquer forma | `pip install`, `git push` e `git commit` ficam para depois | aceita |
| 034 | Dependências em cache próprio do Nexus, e não em `~/.cargo` | um projeto malicioso poderia alterar bibliotecas que você compila fora do sandbox | baixa de novo o que você já tem | aceita |
| 035 | SQLite também para as próximas memórias; busca por significado (fase 5) dentro dele ou em um índice ao lado, sem servidor de banco nem Docker | um usuário e uma máquina: volume pequeno, e a RAM já é disputada pelo modelo e pelo `cargo` | rever se houver várias máquinas, muita escrita simultânea ou milhões de vetores; a troca fica atrás de `MemoryStore` | aceita |
| 036 | Notas do contexto: as que combinam com o pedido e, até completar 5, as mais recentes | só por palavras, uma preferência como "responda curto" quase nunca apareceria | pode entrar nota sem relação com o pedido | aceita |
| 037 | A conversa anterior leva as ações de cada pedido, sem o resultado delas | só com pedidos e respostas, o 7B passou a dizer que fez sem usar ferramenta; como bloco de dados, alterou arquivos sem pedido | gasta um pouco mais de contexto; medido com poucas conversas | aceita |
| 038 | Repositório público já, com Apache 2.0 (ADR 014) | decisão do autor | falhas ficam visíveis: corrigir antes de documentar | aceita |
| 039 | Com rede, o Cargo roda em uma pasta vazia, com `--manifest-path` | o `.cargo/config.toml` do projeto pode mandar executar um programa | registro próprio configurado no projeto não funciona no download | aceita |
| 040 | Repositório git é reconhecido pela estrutura, e não só pelo nome `.git` | qualquer pasta com `HEAD`, `objects` e `refs` pode executar código no próximo comando git | repositório bare dentro do projeto fica só leitura | aceita |
| 041 | Modelo e comandos no `nexus.slice`, com teto de RAM igual ao total menos `memory.reserve_mb`; na falta, morre primeiro o comando, depois o modelo | o desktop nunca paga pela falta de memória do Nexus | precisa do systemd do usuário; o modelo ligado sem o `just modelo` fica fora do teto | aceita |
| 042 | Contexto do modelo em Q8, sem cache de conversas antigas, e descanso após 10 minutos parado | ~840 MiB de VRAM e até 8 GB de RAM a menos; parado, devolve ~6 GB de VRAM | leitura do contexto cheio ~10% mais lenta; se outro programa ocupar a placa, o modelo cai ao acordar | aceita |
| 043 | Modo ausente: sem resposta do usuário, o Nexus segue o melhor caminho até o fim e depois tenta os outros, cada um em uma cópia do projeto | o trabalho não para em uma pergunta | gasta mais GPU, disco e tempo; exige limites de caminhos | desenho aceito, sem data (`BACKLOG.md`, seção 5) |
| 044 | Limite de cada comando pela RAM livre, sem contar os pesos do modelo; abaixo de 1 GB, não executa | o uso do navegador varia, e o sistema conta os pesos do modelo como livres | um comando pode ser recusado com a máquina cheia | aceita |
| 045 | `just modelo` encolhe primeiro o contexto (até 16 mil) e depois as camadas na placa; o `nexusd` usa a janela que o servidor abriu | liga mesmo com a placa ocupada | a conta foi medida só com o 7B; não volta ao normal sozinho | aceita |
| 046 | Copiar o projeto antes de cada comando e guardar só o que mudou; `nexusd desfazer` volta uma ação por vez | um comando R2 podia apagar o projeto sem pergunta e sem cópia | ocupa disco (até 5 GB) e ~0,2 s por comando com 3 mil arquivos; o que mudou depois da ação nunca é sobrescrito | aceita |
| 047 | Landlock e seccomp dentro do `bwrap`, aplicados pelo próprio `nexusd` em um modo interno (`landlock` e `seccompiler`) | se o `bwrap` falhar, o comando ainda não sai das pastas dele nem alcança as partes do kernel com mais falhas; um segundo binário poderia ficar desatualizado | exige Linux 6.12 em `x86_64`, senão nenhum comando roda; o seccomp lista o proibido, não o permitido; ~2 ms por comando | aceita; encerra a DT-006 |
| 048 | Ctrl+C cancela a tarefa; um segundo, ou um sem tarefa, sai (`signal-hook`). Os comandos rodam em outro grupo de processos | o terminal manda o Ctrl+C ao grupo inteiro, e o comando morreria antes de o Nexus cancelar, parecendo falha | a cópia do projeto, antes de um comando, não é interrompida: com 20 mil arquivos, o cancelamento pode esperar alguns segundos; um terceiro Ctrl+C encerra à força | aceita |
| 049 | Cada pedido leva a visão do projeto (linguagem, como conferir, arquivos), montada pelo código, e o esquema de `run_command` só aceita os programas permitidos | sem ela, o 7B procurava a palavra do pedido no código e desistia; com o prompt v3, foi de 2 para 10 em 24 nos `evals/` | ocupa até ~2 mil tokens por pedido; a política continua decidindo o que roda | aceita |
| 050 | Mudar ou apagar um teste que já existia pede aprovação; se um comando fizer isso, o teste volta sozinho | mesmo com a regra no prompt, o 7B mudou o teste em vez do código em 2 de 3 rodadas do E01 | pergunta a mais quando o pedido é mesmo mudar testes, inclusive incluir um `use` no começo; vale por nome de arquivo e `#[cfg(test)]`; `cargo fmt` e `go fmt` ficam de fora; sem a cópia do projeto (R4), não há o que devolver | aceita |
| 051 | Qwen3.5-9B como modelo principal, com janela de 64 mil; na máquina do autor, 6 GB de RAM e 512 MB de VRAM ficam para o resto | 25 em 33 nos `evals/`, contra 14 do 7B com o mesmo prompt; dobrar a janela custou só ~570 MB | ~60% mais lento por tarefa; ler 57 mil tokens do zero leva 3 min; o Qwen2.5-3B não serve de drafter para ele (vocabulário diferente): o candidato é o Qwen3.5-0.8B | aceita, substitui a 019 |
| 052 | Janela em Tauri, cliente fino do `nexusd` por soquete Unix, com HTML e JS sem framework | uma interface de verdade em Rust, sem levar bibliotecas gráficas para o `nexusd`; toda decisão continua nele | WebKitGTK e centenas de dependências, isoladas em `desktop/` | aceita; a CLI em Go (005) espera decisão |
| 053 | `write_file` também substitui um arquivo, se o modelo já viu inteira a versão atual | separar uma página em três arquivos gastou ~metade dos 94 s repetindo o texto antigo; quem viu tudo não perde partes sem querer, e o desfazer guarda a versão anterior | o modelo ainda pode encurtar o arquivo; o resultado mostra as linhas antes e depois | aceita |
| 054 | Cliente MCP próprio, por entrada e saída padrão, no lugar do `rmcp` | bastam iniciar, listar e chamar; o `rmcp` traria o `tokio`, que o Nexus não usa, e teve 6 versões em dezembro; tudo que chega tem limite de tamanho e de tempo | manter o cliente quando o protocolo mudar; sem HTTP nem login | aceita |
| 055 | Versão medida pelo tamanho da tarefa que o Nexus termina sozinho, com regra de salto (seção 4.1) | número de versão passa a significar capacidade provada, e não quantidade de novidades | exige criar e guardar tarefas inéditas a cada versão | aceita |
| 056 | O agente se chama Nexus; antes era Jarvis | "Jarvis" é nome de personagem de outra empresa | "Nexus" é nome comum em software, então a proteção como marca é fraca e outros produtos o usam; os dados brutos em `evals/` guardam o nome antigo | aceita |
| 057 | `remember` também guarda notas sobre o usuário, que valem em todos os projetos e entram sempre no contexto (até 10); muda a ADR 036 | o nome dito em um projeto não era conhecido nos outros | uma nota ruim alcança todos os projetos; por isso é R3 e a pergunta diz "TODOS os projetos" | aceita |
| 058 | Data, hora e modelo ligado entram como dado em cada pedido (`<data source="environment">`), sem ferramenta | sem isso, o 9B inventou a data e não sabia qual modelo era | o começo do pedido muda a cada minuto | aceita |
| 059 | As conversas não vencem mais; o usuário apaga uma por uma na janela, e marca se cada resultado serviu | são o registro do que o Nexus faz bem ou mal no uso real, e a base para sair da alpha | o banco só cresce; nada sai do computador | aceita |
| 060 | Memória vem antes das tarefas longas, e o RAG passa da fase 5 para a 0.5, ainda na alpha | sem lembrar nem achar o código certo, uma tarefa longa se perde; o usuário precisa disso já na alpha | internet, programas e pastas ficam para depois; o índice ocupa disco e CPU | aceita |
| 061 | `git_branch` e `git_commit` são ferramentas próprias, com o git no sandbox: o commit é montado fora do projeto, mostrado e só então gravado, com o `.git` gravável menos `config`, `hooks`, `info`, `modules` e `worktrees`; muda a ADR 018 | o usuário aprova o conteúdo exato (o hash da árvore), e não uma intenção; ganchos, filtros e a `main` não dependem do modelo | repositório com filtro, como o Git LFS, fica só para o usuário; o ignore global do git não vale aqui; o Nexus lê nome e e-mail do `~/.gitconfig`; sem apagar branch nem reescrever histórico; só o primeiro commit do projeto pode ir para a `main` | aceita |
| 062 | `git_push` envia o branch atual para o GitHub, com R4: o git que usa a rede parte de um repositório vazio, com o endereço já conferido e uma chave só do Nexus em `~/.config/nexus/github-token` | a configuração de um projeto poderia desviar o envio ou a chave; a senha do `gh` está no cofre do sistema, que é proibido, e pode até apagar repositórios | o usuário cria a chave e o repositório; nunca força nem envia a `main`; um commit com segredo bloqueia tudo; nesse envio, o sandbox alcança a rede inteira | aceita |
| 063 | Comunicação e visão saem da 1.9 e formam a 0.5, nesta ordem: falar com ele, resposta em voz, tela e webcam. O RAG e as versões seguintes descem um número (muda a ADR 060). O histórico da tela guarda 3 dias de prints no disco (desenho em `docs/BACKLOG.md`, seção 5); muda a ADR 055 | falar é independente do resto e útil todo dia; o histórico evita explicar o que está na tela | até 5 GB de disco; a visão disputa a VRAM com o contexto; um print pode mostrar um segredo, por isso há pausa e os comandos do sandbox não alcançam a pasta | aceita |
| 064 | Tarefas passadas se acham comparando as palavras do pedido com as últimas 500 do projeto, em memória, sem índice; até 3 entram, primeiro as que serviram, depois as que não serviram | os pedidos são curtos e poucos: um índice duplicaria texto e exigiria migração; pedido como "pode começar" usa o assunto da conversa | não acha sinônimos, que ficam para o RAG; aviso só nos pedidos que têm alguma, para as instruções não mudarem; desliga com `memory.past_tasks = false` | aceita |
| 065 | Quando o usuário não avalia, o Nexus dá um palpite a partir do que já está gravado: algo rodou bem depois da última mudança, parou sem terminar, foi desfeito ou o pedido seguinte reclama. O palpite aparece como palpite e vale menos que a avaliação | quase ninguém clica: nas 18 primeiras tarefas, nenhuma foi avaliada | teste que passa não prova que era o pedido; reclamação se acha por frases fixas | aceita |
| 066 | A lição sai de uma chamada à parte ao modelo depois da avaliação, e vira nota do projeto só quando o usuário manda guardar, com o texto que ele deixar | texto malicioso salvo viraria instrução amanhã; sem saber o motivo, o modelo não deve inventar, então a janela pergunta | a primeira avaliação depois de um descanso acorda o modelo; não há tabela própria | aceita |

As de 001 a 053 são de 2026-12-28; as de 054 a 066, de 2026-12-29.

## 13. Em aberto

1. (Resolvido, ADR 051) O modelo principal é o Qwen3.5-9B.
2. (Adiado, ADR 016) Drafter 7B ou 3B? E qual configuração da matriz 5.3.1 vence? Medir `G` e `L` primeiro.
   - O algoritmo próprio está descrito na 5.3.1; falta baratear a conferência.
3. A primeira integração será LibreOffice, como está na fase 3, ou Blender/Bevy por causa do seu jogo?
4. (Resolvido, ADR 063) Haverá voz, na 0.5, como mais um adaptador de interface.

## 14. Pilares do harness

O modelo só recebe texto e devolve texto. O harness é tudo em volta dele, e é o que transforma texto em trabalho feito.

| Pilar | Pergunta que responde | Módulo |
|---|---|---|
| Orquestração | qual é o próximo passo e quando parar? | `agent` |
| Cognição | o que o modelo vê e como a resposta vira decisão? | `agent` + `inference` |
| Memória | o que lembrar, por quanto tempo? | `memory` |
| Ferramentas próprias | o que o Nexus sabe fazer sozinho? | `tools` |
| MCP | como usar ferramentas feitas por outros? | `tools` (adaptador) |
| Segurança | isso pode ser feito? | `policy` |
| Observabilidade | o que aconteceu e por quê? | `telemetry` |

Segurança e observabilidade são transversais: nenhum outro pilar funciona sem passar por elas.

### 14.1 Orquestração

Controla o laço. É código determinístico; o modelo não decide quando parar por limite nem pula etapas.

Estados: `planejando → pensando → autorizando → executando → verificando → pensando ... → encerrado`.

**Fase 1:**

- uma ação por passo, sem paralelismo;
- limites: 25 passos, 15 minutos e 3 respostas inválidas seguidas;
- mesma ferramenta com os mesmos argumentos 3 vezes, mesmo alternando com outras que também não trazem novidade (ADR 031): encerrar com `no_progress`;
- erro de ferramenta e negação voltam ao modelo como resultado, não derrubam o laço;
- cada passo é salvo antes do próximo;
- o motivo de encerramento é sempre um dos listados em `docs/CONTRATOS.md`, seção 6.

**Depois:** plano com subtarefas (fase 2), retomada de sessão (fase 2). Vários agentes: só se `evals/` provar ganho.

### 14.2 Cognição

Monta o que o modelo lê e interpreta o que ele responde.

**Fase 1:**

- montagem do contexto nesta ordem: instruções, ferramentas, notas de memória, pedido, histórico recente;
- o pedido atual nunca é cortado. O histórico é cortado do mais antigo para o mais novo;
- chamada de ferramenta e seu resultado são cortados juntos, nunca separados;
- saída em JSON restrita por esquema, e validada de novo no núcleo;
- papéis `rapido` e `principal` resolvidos por configuração;
- instruções do sistema em arquivo versionado, com teste de snapshot.

**Depois:** resumo automático do histórico (fase 2), escolha das ferramentas por passo (fase 2), dupla 14B e drafter (seção 5.3.1).

### 14.3 Memória

| Tipo | Conteúdo | Onde fica | Fase |
|---|---|---|---|
| De trabalho | mensagens do contexto atual | RAM | 1 |
| De sessão | passos, resultados e plano | SQLite | 1 |
| De longo prazo | notas curtas: preferências, decisões, fatos do projeto | SQLite com busca textual | 1 |
| De episódios | tarefas passadas: pedido, resultado e se serviu | SQLite | 0.4 |
| De lições | o que deu certo ou errado, tirado dos episódios | notas do projeto (ADR 066) | 0.4 |
| Do projeto | mapa dos arquivos, funções e comandos de teste | SQLite | 0.4 |
| Semântica (RAG) | trechos de documentos e código por palavra e por sentido | SQLite, com índice vetorial | 0.6 |

Regras:

- Nota tem texto curto, origem, projeto e data. As notas sobre você entram sempre no contexto, até 10 (ADR 057). Das outras entram até 5: primeiro as que têm palavras do pedido, depois as mais recentes (ADR 036).
- Gravar nota pede aprovação. Um texto malicioso salvo hoje viraria instrução amanhã.
- Notas entram no contexto como dados, marcadas como tal.
- Segredo nunca vira nota. O filtro é por formato e não pega tudo; a aprovação mostra o texto inteiro.
- Nota do modelo vale só para o projeto atual. Nota para todos os projetos, só você cria.
- Você pode listar, criar, corrigir e apagar qualquer nota com `nexusd notas`.
- RAG entra na 0.6 (ADR 060). Antes dele, tarefas em um projeto grande medem a busca textual; ele só fica ligado se melhorar esse resultado.

### 14.4 Ferramentas próprias

Rodam dentro do Nexus, escritas em Rust. São a primeira escolha para o que é central.

| Ferramenta | Argumentos | Nível | Fase |
|---|---|---|---|
| `list_files` | caminho | R0 | 1 |
| `read_file` | caminho, linha inicial, quantidade | R0 | 1 |
| `search_text` | texto literal, caminho | R0 | 1 |
| `write_file` | caminho, conteúdo | R1 | 1 |
| `edit_file` | caminho, trecho antigo, trecho novo | R1 | 1 |
| `run_command` | programa, lista de argumentos | R2 | 1 |
| `remember` | texto da nota, e se é do projeto ou sobre o usuário | R3 | 1 |
| `git_init` | nenhum | R3 | 0.3 |
| `git_branch` | nome | R3 | 0.3 |
| `git_commit` | mensagem, caminhos | R3 | 0.3 |
| `git_push` | nenhum | R4 | 0.3 |
| `run_tests` | projeto | R2 | 2 |
| conectores da seção 7 | por operação | R2 a R4 | 3 em diante |

Regras:

- Nomes e descrições em inglês e curtos, porque modelos pequenos acertam mais assim. A conversa com você continua em português.
- Toda ferramenta declara nome, descrição, esquema dos argumentos, nível de risco, timeout e limite de saída.
- `edit_file` falha se o trecho antigo não aparecer exatamente uma vez.
- `write_file` cria um arquivo ou substitui um que o modelo já viu inteiro nesta conversa e que não mudou depois (ADR 053). `edit_file` guarda a versão anterior fora do workspace; se não conseguir, não edita.
- `list_files` e `search_text` pulam `.git`, o que o `.gitignore` ignora e arquivos de credenciais, e não seguem links.
- Escrita em `.git/`, ou em qualquer pasta que o git aceite como repositório, é negada, pois a configuração e os hooks do git executam código. A exceção são as ferramentas `git_*` (ADRs 061 e 062).
- Acesso a arquivo por diretório com capacidade (`cap-std`), que barra `..` e link simbólico que sai do workspace.
- `run_command` só aceita programas da lista permitida e não usa shell.

### 14.5 MCP

MCP (Model Context Protocol) é um protocolo padrão para ligar aplicações de IA a ferramentas externas. Funciona como uma tomada: qualquer programa que fale MCP pode ser plugado sem código específico no Nexus.

- **Cliente:** quem usa as ferramentas. É o papel do Nexus.
- **Servidor:** quem oferece ferramentas. Pode ser feito por terceiros ou por você.
- **Transporte:** na fase 1, só processo local por entrada e saída padrão. Sem HTTP.

Fluxo: o Nexus inicia o servidor, pergunta quais ferramentas ele tem, registra as permitidas e as chama quando o modelo pedir.

| Situação | Use |
|---|---|
| operação central, frequente ou sensível | ferramenta própria |
| já existe servidor bom e mantido | MCP |
| integração em outra linguagem, como Python do Blender | servidor MCP seu |
| ferramenta que outros programas também usarão | servidor MCP seu |

Regras:

- O laço não sabe se a ferramenta é própria ou MCP. As duas chegam pela porta `ToolSource`.
- Nome no formato `mcp__servidor__ferramenta`, para não colidir nem imitar uma ferramenta própria.
- Só servidores e ferramentas listados na configuração. Ferramenta nova que aparecer fica bloqueada.
- Nível padrão R3. O nível vem da sua configuração, nunca do que o servidor declara.
- Se a descrição ou o esquema mudar desde a aprovação (comparação por hash), bloquear e avisar.
- O servidor roda no mesmo sandbox dos comandos, sem rede e com variáveis de ambiente limpas, e não há opção para mudar isso. Ele só lê o projeto, sem os segredos, e as pastas de fora que você listar. Se um segredo aparecer ou for trocado, o servidor é religado antes da próxima chamada.
- Descrições e resultados são dados não confiáveis, com limite de tamanho.
- Servidor caiu, demorou ou respondeu algo inválido: é religado na próxima chamada. Na terceira vez, suas ferramentas saem da lista e o Nexus continua.
- Cliente próprio, só no adaptador (ADR 054). Fala a versão 2026-07-28 do protocolo e as antigas, de 2024-11-05 a 2025-11-25.
- O formato dos argumentos passa por um filtro: só sobra o que o `llama-server` entende. Um formato estranho bloqueia aquela ferramenta, e não todos os pedidos.

### 14.6 Segurança

As regras estão na seção 8. Aqui, o caminho de uma ação:

```
ação proposta → esquema válido? → nível de risco → política
   → (pergunta a você, se preciso) → grava auditoria → emite Permission
   → executa → grava resultado na auditoria
```

- `Permission` tem construtor privado em `tools/core`. Só o serviço de ferramentas consegue criá-la, depois da política. Assim o compilador impede executar sem autorização.
- A permissão serve para uma única ação, a que foi mostrada.
- Falhou a gravação da auditoria: a ação não executa.
- O pedido de aprovação escapa caracteres de controle, para que um texto malicioso não altere o que você vê no terminal.
- A configuração fica em `~/.config/nexus/`, fora do workspace. Um projeto baixado não pode mudar a política.
- Sandbox indisponível: `run_command` e MCP ficam desligados. Nunca há execução sem ele.

### 14.7 Observabilidade

Métricas e logs estão na seção 10. **Fase 1:** um span por etapa do laço, as métricas de agente, modelo, ferramentas e segurança, logs JSON em arquivo e `nexus stats`.

No `core` são permitidas só as fachadas `tracing` e `metrics`, que não fazem E/S. Exportadores ficam em `telemetry`.

Teste de qualidade deste pilar: dada uma tarefa que falhou, deve ser possível dizer em qual passo e por quê só com logs e auditoria, sem rodar de novo.

### 14.8 Um passo, de ponta a ponta

1. **Orquestração** abre o passo e confere os limites.
2. **Memória** fornece histórico e notas relevantes.
3. **Cognição** monta o contexto, chama o modelo e valida a resposta.
4. **Segurança** autoriza, pergunta ou nega.
5. **Ferramenta própria ou MCP** executa no sandbox.
6. **Memória** salva o resultado.
7. **Orquestração** decide: continuar ou encerrar.

**Observabilidade** registra cada um desses pontos.

### 14.9 Ordem de construção

Uma etapa por sessão do Claude Code. Só avance com `just check` passando.

Ordem de execução (ADR 017): M1, 1, 2, 3, 7, 4, 5, 6, 8, 9, 10. Na etapa 7 as ferramentas ainda são falsas.

| # | Etapa | Pronto quando |
|---|---|---|
| 1 | Workspace, `justfile`, lints, teste de arquitetura | uma importação proibida em `core` quebra o `just check` |
| 2 | `kernel` e `telemetry` | log JSON e uma métrica aparecem |
| 3 | `agent/core`: laço com modelo e ferramentas falsos | há teste para cada motivo de encerramento |
| 4 | `policy`: níveis, aprovação e auditoria | R5 é sempre negado; auditoria adulterada é detectada |
| 5 | `tools`: arquivos | testes de fuga por `..`, link simbólico e `.git/` passam |
| 6 | `tools`: `run_command` com sandbox | processo filho sem rede, sem ler a home, sem escrever em `.git/`, morto no timeout |
| 7 | `inference`: `llama-server` | o modelo escolhido na M1 pede `read_file` corretamente, com ferramenta falsa |
| 8 | `memory`: sessão e notas | a nota salva reaparece na sessão seguinte |
| 9 | `tools`: cliente MCP | ferramenta fora da lista é bloqueada; servidor morto não derruba o Nexus |
| 10 | Ponta a ponta e primeiros `evals/` | critério de saída da fase 1 |

Segurança vem antes das ferramentas de propósito: nenhuma ferramenta existe nem por um dia sem política.

### 14.10 O que cada pilar ganha, e quando

| Pilar | 0.3 e 0.4 | 0.6 e 0.7 | 0.8 a 0.11 | Depois da 1.0 |
|---|---|---|---|---|
| Orquestração | commit e branch (0.3) | plano em disco, subtarefas, retomada depois de queda (0.7) | - | modo ausente, fila de tarefas; equipe só na 3.0 |
| Cognição | resumo da conversa, escolha do contexto e das ferramentas por passo (0.4) | trechos do RAG com a fonte (0.6); revisão do próprio trabalho (0.7) | páginas da internet como dado não confiável (0.8) | receitas aprendidas, modelo ajudante ou maior |
| Memória | episódios, lições, mapa do projeto, dados de treino (0.4) | busca por palavra e sentido (0.6) | cópia e restauração (0.10) | ajuste fino com os dados guardados |
| Ferramentas | git (0.3) | busca semântica (0.6) | internet (0.8), programas e pastas (0.9) | conectores da seção 7 |
| Segurança | commit sempre pergunta, segredo não entra (0.3); segredo fora dos dados de treino (0.4) | arquivo de segredo fora do índice (0.6) | rede por lista (0.8), pastas por lista (0.9), limpeza da auditoria (0.10) | permissões marcadas antes, para o modo ausente |
| Observabilidade | tela de métricas (0.4) | acerto da busca e tempo de índice (0.6) | aviso quando piorar (0.10) | comparação automática de modelos |

**Dados para treino (0.4):** cada tarefa vira pedido, ações e resultado, separada por "serviu" e "não serviu", sem segredos e só neste computador.

**RAG (0.6):** modelo de busca pequeno, na CPU; código dividido por função; só o que mudou é indexado de novo; toda resposta cita o arquivo e a linha.
