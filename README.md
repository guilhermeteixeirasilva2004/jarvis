# Nexus

Assistente pessoal que roda inteiro no seu computador. Ele lê e altera os arquivos de um projeto, roda testes e conversa em português, com um modelo local. Escrito em Rust.

**Versão alpha 0.1.** Feita e testada em uma máquina só: Ubuntu 26.04, GTX 1080 de 8 GB, 16 GB de RAM. Ele erra: nas nossas 20 tarefas de teste, o modelo acerta cerca de 2 em cada 3. Use em projetos com cópia guardada.

## O que ele faz para não estragar nada

- Só mexe na pasta do projeto que você abriu, e nunca lê segredos, como `.env` e `~/.ssh`.
- Os programas que ele roda ficam isolados e sem internet. Baixar dependências é a exceção, e ele pergunta antes.
- Ações arriscadas mostram o que vai acontecer e esperam sua resposta.
- Faz branch e commit no git quando você pede, e mostra cada mudança antes. Na `main`, só o primeiro commit do projeto.
- Envia um branch para o GitHub se você pedir e aprovar a lista de commits. Nunca envia a `main` nem apaga o que já está lá.
- `nexusd desfazer` volta as últimas mudanças em arquivos.

## Instalar

Precisa de Linux com systemd, placa NVIDIA com 8 GB e uns 8 GB livres em disco, fora a compilação.

1. Pacotes do sistema. A segunda linha é só para a janela:

   ```sh
   sudo apt install build-essential curl git bubblewrap python3
   sudo apt install libwebkit2gtk-4.1-dev librsvg2-dev
   ```

2. Rust, por <https://rustup.rs>, e depois o `just`:

   ```sh
   cargo install just --locked
   ```

3. O programa que roda o modelo:

   ```sh
   mkdir -p ~/.local/opt/llama.cpp-b13758 && cd ~/.local/opt/llama.cpp-b13758
   base=https://github.com/ggml-org/llama.cpp/releases/download/b13758
   curl -L $base/llama-b13758-bin-ubuntu-cuda-12.8-x64.tar.gz | tar xz
   curl -L $base/cudart-llama-b13758-bin-ubuntu-cuda-12.8-x64.tar.gz | tar xz
   ```

4. O modelo, de 5,7 GB:

   ```sh
   mkdir -p ~/.local/share/nexus/models && cd ~/.local/share/nexus/models
   curl -LO https://huggingface.co/unsloth/Qwen3.5-9B-GGUF/resolve/main/Qwen3.5-9B-Q4_K_M.gguf
   ```

5. A configuração, em `~/.config/nexus/config.toml`:

   ```toml
   [models.roles.principal]
   file = "Qwen3.5-9B-Q4_K_M.gguf"
   sha256 = "03b74727a860a56338e042c4420bb3f04b2fec5734175f4cb9fa853daf52b7e8"
   temperature = 0.2

   [context]
   window_tokens = 49152

   [memory]
   vram_reserve_mb = 512
   ```

   As outras opções estão em [`docs/DADOS.md`](docs/DADOS.md), seção 5.

## Abrir

Na pasta deste repositório, em um terminal que fica aberto:

```sh
just modelo
```

Em outro:

```sh
just interface              # a janela
just conversar ~/projeto    # ou no terminal
```

Só um Nexus por vez. Se algo não ligar, `cargo run -p nexus-app --bin nexusd` confere o ambiente e diz o que falta.

## Enviar para o GitHub

O Nexus não usa a sua senha do GitHub. Crie uma chave só para ele:

1. No GitHub: Settings, Developer settings, Personal access tokens, Fine-grained tokens, Generate new token.
2. Em Repository access, escolha só os repositórios que ele pode alterar. Em Permissions, dê Contents: Read and write, e mais nada.
3. Copie a chave, rode a linha abaixo, cole e aperte Enter. Ela não aparece na tela:

   ```sh
   (umask 077; read -rs CHAVE && printf %s "$CHAVE" > ~/.config/nexus/github-token)
   ```

O repositório precisa já existir e ter a `main`: quem os envia pela primeira vez é você. Para tirar o acesso, apague o arquivo e a chave no GitHub.

## Ferramentas externas

O Nexus usa servidores MCP que você listar na configuração. Nenhum vem ligado, e eles rodam isolados e sem internet. O exemplo está em `docs/DADOS.md`, seção 5.

## Mais

- [`PROJETO.md`](PROJETO.md): arquitetura, decisões e limites conhecidos
- [`docs/AVALIACAO.md`](docs/AVALIACAO.md): as tarefas de teste e as notas
- `just check`: todas as checagens do código

Licença Apache-2.0.
