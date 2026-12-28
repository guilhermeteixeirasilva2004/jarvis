/// Nível de risco de uma ação: `PROJETO.md`, seção 8.3. A ordem é de risco
/// crescente, então o nível de uma ação é o maior entre os seus efeitos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Risk {
    /// Ler dentro do projeto.
    R0,
    /// Escrever dentro do projeto.
    R1,
    /// Executar um programa da lista permitida, no sandbox.
    R2,
    /// Usar a rede ou sair do projeto.
    R3,
    /// Publicar, apagar em massa ou sobrescrever sem cópia.
    R4,
    /// Proibido sempre. É também o nível do que ninguém classificou.
    R5,
}

impl Risk {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::R0 => "R0",
            Self::R1 => "R1",
            Self::R2 => "R2",
            Self::R3 => "R3",
            Self::R4 => "R4",
            Self::R5 => "R5",
        }
    }
}
