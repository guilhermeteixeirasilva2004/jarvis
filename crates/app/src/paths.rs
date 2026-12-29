use std::path::PathBuf;

/// Pastas do Jarvis: `docs/DADOS.md`, seção 1.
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
    /// O próprio Jarvis, que o sandbox executa para se restringir.
    pub launcher: PathBuf,
    pub config_file: PathBuf,
    pub models: PathBuf,
    pub state: PathBuf,
    /// Onde fica o soquete do systemd do usuário. Vazio se não houver um.
    pub runtime: PathBuf,
}

impl Paths {
    #[must_use]
    pub fn new(home: PathBuf, runtime: PathBuf) -> Self {
        let data = home.join(".local/share/jarvis");
        Self {
            database: data.join("jarvis.db"),
            audit: data.join("audit"),
            snapshots: data.join("snapshots"),
            artifacts: data.join("artifacts"),
            cache: data.join("cache"),
            server_pins: data.join("mcp.json"),
            // Vale mesmo se o arquivo já foi trocado por uma compilação nova.
            launcher: "/proc/self/exe".into(),
            models: data.join("models"),
            config_file: home.join(".config/jarvis/config.toml"),
            state: home.join(".local/state/jarvis"),
            runtime,
            home,
        }
    }

    /// `None` se `HOME` faltar ou não for um caminho absoluto.
    #[must_use]
    pub fn from_env() -> Option<Self> {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default();
        home.is_absolute().then(|| Self::new(home, runtime.into()))
    }
}
