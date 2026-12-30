---
name: salvar
description: Confere, faz o commit do trabalho atual do Nexus e pergunta antes de enviar ao GitHub
disable-model-invocation: true
---

Salve o trabalho atual. Observação do usuário, se houver: $ARGUMENTS

1. Rode `git status -sb` e `git diff HEAD --stat`. Se não há nada para salvar, diga isso e vá ao passo 6.
2. Se estiver na `main`, pare e proponha um nome de branch.
3. Rode `just check`. Se mexeu em `desktop/`, rode também `just interface-check`; se mexeu em dependência ou segurança, `just sec`. Falhou: não faça o commit, mostre o erro e pergunte. Se o usuário tem pressa, ofereça um commit `wip` que diga o que falhou.
4. Liste os arquivos que vão entrar. `ram-e-vram.md` fica fora. Arquivo novo que você não criou, ou que pareça segredo ou assunto de trabalho: pergunte antes, porque o repositório é público.
5. Adicione os arquivos pelo nome, nunca com `git add -A`, e faça o commit no formato do `CLAUDE.md`.
6. Se há commits que não estão no GitHub, liste-os e pergunte se pode enviar. Só envie depois do ok, nunca com `--force`. Depois, confira com `git status -sb`.
7. Veja se a janela instalada está atrasada: compare `stat -c %Y ~/.local/lib/nexus/nexusd` com `git log -1 --format=%ct -- crates desktop`. Se for mais antiga, avise que falta o `just instalar`; não rode sem o ok.
8. Termine em até 5 linhas: o commit, se foi enviado, o que ficou de fora e o que falta.
