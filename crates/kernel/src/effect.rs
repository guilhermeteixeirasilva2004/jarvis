/// O que uma ação vai tocar, dito pela ferramenta a partir dos argumentos. A
/// ferramenta descreve; quem dá o nível de risco é a política.
///
/// Os textos vêm do modelo: são dados não confiáveis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Caminho relativo ao projeto, ou absoluto.
    ReadPath(String),
    WritePath(String),
    /// O arquivo escrito tem testes que já existiam, e eles mudam ou somem.
    ChangeTests,
    /// Programa e lista de argumentos, sem shell.
    RunProgram {
        program: String,
        args: Vec<String>,
    },
    /// Não deu para guardar o projeto antes, então não dá para desfazer.
    WithoutCopy,
    /// Uma ferramenta de um servidor externo, pelo nome que ela tem lá. O sandbox
    /// limita o que o servidor alcança, mas ninguém sabe o que ele faz por dentro.
    CallServer {
        server: String,
        tool: String,
    },
    /// Texto que volta ao contexto em conversas futuras.
    SaveNote(String),
    /// O mesmo, mas sobre o usuário: volta em todos os projetos.
    SaveUserNote(String),
    /// Cria um branch no projeto e passa para ele, sem mudar nenhum arquivo.
    GitBranch {
        name: String,
        from: String,
    },
    GitCommit(Box<CommitPlan>),
    /// Começa um repositório em um projeto que ainda não tem.
    GitInit,
    GitPush(Box<PushPlan>),
}

/// O que sai deste computador em um envio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushPlan {
    pub url: String,
    pub branch: String,
    /// O commit exato que será enviado.
    pub head: String,
    /// Hash curto e título de cada um que o servidor ainda não tem.
    pub commits: Vec<String>,
    /// `Nome <e-mail>`: também ficam visíveis lá.
    pub authors: Vec<String>,
}

/// Um commit pronto, montado à parte, antes de alguém o aprovar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitPlan {
    pub branch: String,
    /// O repositório ainda não tem nenhum commit. Só este pode ir para a `main`.
    pub first: bool,
    /// `Nome <e-mail>`, que fica no commit para sempre.
    pub author: String,
    pub message: String,
    pub files: Vec<FileChange>,
    /// Mudaram, mas têm cara de segredo.
    pub left_out: Vec<String>,
    /// Hash do git para o conteúdo inteiro: dois iguais gravam os mesmos arquivos.
    pub tree: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub added: usize,
    pub removed: usize,
    /// As linhas que mudam, como o git as mostra; cortado se for grande.
    pub diff: String,
}

/// O branch que guarda o que está pronto. Ninguém grava direto nele.
#[must_use]
pub fn is_main_branch(name: &str) -> bool {
    ["main", "master", "trunk"].contains(&name)
}
