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
}
