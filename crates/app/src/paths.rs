use std::path::PathBuf;

/// Pastas do Jarvis: `docs/DADOS.md`, seção 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub home: PathBuf,
    pub audit: PathBuf,
    pub snapshots: PathBuf,
    pub config_file: PathBuf,
    pub models: PathBuf,
    pub state: PathBuf,
}

impl Paths {
    /// `None` se `HOME` faltar ou não for um caminho absoluto.
    #[must_use]
    pub fn from_env() -> Option<Self> {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        home.is_absolute().then(|| Self {
            audit: home.join(".local/share/jarvis/audit"),
            snapshots: home.join(".local/share/jarvis/snapshots"),
            config_file: home.join(".config/jarvis/config.toml"),
            models: home.join(".local/share/jarvis/models"),
            state: home.join(".local/state/jarvis"),
            home,
        })
    }
}
