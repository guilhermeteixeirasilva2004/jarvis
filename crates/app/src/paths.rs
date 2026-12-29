use std::path::PathBuf;

/// Pastas do Nexus: `docs/DADOS.md`, seção 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub home: PathBuf,
    /// Sessões, passos e notas.
    pub database: PathBuf,
    pub audit: PathBuf,
    pub snapshots: PathBuf,
    pub artifacts: PathBuf,
    pub cache: PathBuf,
    /// O que o usuário aceitou de cada ferramenta externa.
    pub server_pins: PathBuf,
    /// O próprio Nexus, que o sandbox executa para se restringir.
    pub launcher: PathBuf,
    pub config_file: PathBuf,
    /// Chave que o usuário cria no GitHub, só para o Nexus enviar branches.
    pub github_token: PathBuf,
    pub models: PathBuf,
    /// Onde o `llama.cpp` foi descompactado.
    pub llama: PathBuf,
    pub state: PathBuf,
    /// Onde fica o soquete do systemd do usuário. Vazio se não houver um.
    pub runtime: PathBuf,
}

impl Paths {
    #[must_use]
    pub fn new(home: PathBuf, runtime: PathBuf) -> Self {
        let data = home.join(".local/share/nexus");
        Self {
            database: data.join("nexus.db"),
            audit: data.join("audit"),
            snapshots: data.join("snapshots"),
            artifacts: data.join("artifacts"),
            cache: data.join("cache"),
            server_pins: data.join("mcp.json"),
            // Vale mesmo se o arquivo já foi trocado por uma compilação nova.
            launcher: "/proc/self/exe".into(),
            models: data.join("models"),
            llama: home.join(".local/opt/llama.cpp-b13758"),
            config_file: home.join(".config/nexus/config.toml"),
            github_token: home.join(".config/nexus/github-token"),
            state: home.join(".local/state/nexus"),
            runtime,
            home,
        }
    }

    /// `None` se `HOME` faltar ou não for um caminho absoluto.
    #[must_use]
    pub fn from_env() -> Option<Self> {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default();
        let mut paths = home
            .is_absolute()
            .then(|| Self::new(home, runtime.into()))?;
        if let Some(llama) = std::env::var_os("LLAMA_DIR").filter(|dir| !dir.is_empty()) {
            paths.llama = llama.into();
        }
        Some(paths)
    }
}
