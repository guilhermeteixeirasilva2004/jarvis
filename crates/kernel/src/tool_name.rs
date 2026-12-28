use std::fmt;
use std::str::FromStr;

/// Nome de ferramenta válido: `[a-z0-9_]`, de 1 a 64 caracteres.
///
/// O formato está em `docs/CONTRATOS.md`, seção 2.
///
/// ```
/// use jarvis_kernel::ToolName;
///
/// let name: ToolName = "read_file".parse()?;
/// assert_eq!(name.as_str(), "read_file");
/// assert!("rm -rf".parse::<ToolName>().is_err());
/// # Ok::<(), jarvis_kernel::ToolNameError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ToolName(String);

/// Motivo da recusa. Não repete o texto recebido, que é dado não confiável.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ToolNameError {
    #[error("tool name is empty")]
    Empty,
    #[error("tool name exceeds {} characters", ToolName::MAX_LEN)]
    TooLong,
    #[error("tool name accepts only a-z, 0-9 and _")]
    InvalidCharacter,
}

impl ToolName {
    pub const MAX_LEN: usize = 64;

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for ToolName {
    type Err = ToolNameError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text.is_empty() {
            return Err(ToolNameError::Empty);
        }
        // Só ASCII é aceito logo abaixo, então bytes e caracteres coincidem
        // em todo nome válido.
        if text.len() > Self::MAX_LEN {
            return Err(ToolNameError::TooLong);
        }
        if !text
            .bytes()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'))
        {
            return Err(ToolNameError::InvalidCharacter);
        }
        Ok(Self(text.to_owned()))
    }
}

impl fmt::Display for ToolName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_own_and_mcp_names() {
        for name in ["read_file", "mcp__blender__render", "a", "7"] {
            assert_eq!(name.parse::<ToolName>().unwrap().to_string(), name);
        }
    }

    #[test]
    fn accepts_exactly_the_documented_characters() {
        let accepted: String = (0..=0x2FF_u32)
            .filter_map(char::from_u32)
            .filter(|c| c.to_string().parse::<ToolName>().is_ok())
            .collect();
        assert_eq!(accepted, "0123456789_abcdefghijklmnopqrstuvwxyz");
    }

    #[test]
    fn rejects_invalid_character_in_any_position() {
        for name in ["../x", "a b", "a\n", "read-file", "x\0"] {
            assert_eq!(
                name.parse::<ToolName>(),
                Err(ToolNameError::InvalidCharacter)
            );
        }
    }

    #[test]
    fn enforces_length_limits() {
        assert_eq!("".parse::<ToolName>(), Err(ToolNameError::Empty));
        assert!("a".repeat(64).parse::<ToolName>().is_ok());
        assert_eq!(
            "a".repeat(65).parse::<ToolName>(),
            Err(ToolNameError::TooLong)
        );
    }
}
