use std::fmt;
use std::str::FromStr;

use uuid::{Builder, Uuid, Version};

use crate::Timestamp;

/// Motivo da recusa. Não repete o texto recebido, que é dado não confiável.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IdError {
    #[error("id is not a valid UUID")]
    Malformed,
    #[error("id is not a UUIDv7")]
    WrongVersion,
}

macro_rules! define_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        ///
        /// UUIDv7: a ordem dos IDs acompanha a ordem de criação.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(Uuid);

        impl $name {
            /// Quem chama fornece hora e bytes aleatórios: o domínio não os lê.
            #[must_use]
            pub fn from_parts(at: Timestamp, random: [u8; 10]) -> Self {
                Self(Builder::from_unix_timestamp_millis(at.as_millis(), &random).into_uuid())
            }
        }

        impl FromStr for $name {
            type Err = IdError;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                let uuid = Uuid::try_parse(text).map_err(|_| IdError::Malformed)?;
                if uuid.get_version() != Some(Version::SortRand) {
                    return Err(IdError::WrongVersion);
                }
                Ok(Self(uuid))
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0, f)
            }
        }
    };
}

define_id! {
    /// Uma conversa, que pode ter várias tarefas.
    SessionId
}
define_id! {
    /// Um pedido do usuário, do início ao encerramento.
    TaskId
}
define_id! {
    /// Uma volta do laço do agente.
    StepId
}
define_id! {
    /// Uma ação proposta; liga pedido, permissão, auditoria e resultado.
    ActionId
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_form_round_trips() {
        let id = TaskId::from_parts(Timestamp::from_millis(1_798_416_000_123), [0xAB; 10]);
        assert_eq!(id.to_string().parse::<TaskId>(), Ok(id));
    }

    #[test]
    fn later_ids_sort_after_earlier_ones() {
        let early = ActionId::from_parts(Timestamp::from_millis(1), [0xFF; 10]);
        let late = ActionId::from_parts(Timestamp::from_millis(2), [0; 10]);
        assert!(early < late);
        assert!(early.to_string() < late.to_string());
    }

    #[test]
    fn different_random_bytes_give_different_ids() {
        let at = Timestamp::from_millis(5);
        assert_ne!(
            StepId::from_parts(at, [1; 10]),
            StepId::from_parts(at, [2; 10])
        );
    }

    #[test]
    fn rejects_malformed_text() {
        for text in ["", "abc", "0190163d-8694-739b-aea5-966c26f8ad9", "../../x"] {
            assert_eq!(text.parse::<SessionId>(), Err(IdError::Malformed));
        }
    }

    #[test]
    fn rejects_other_uuid_versions() {
        for text in [
            "00000000-0000-0000-0000-000000000000",
            "936da01f-9abd-4d9d-80c7-02af85c822a8",
        ] {
            assert_eq!(text.parse::<SessionId>(), Err(IdError::WrongVersion));
        }
    }
}
