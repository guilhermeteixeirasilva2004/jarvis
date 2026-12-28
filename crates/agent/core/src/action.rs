use std::fmt::Write;

use jarvis_kernel::{ActionId, TaskId, ToolName, ToolNameError};
use serde::Deserialize;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

const MAX_REASON_CHARS: usize = 200;

/// Por que a resposta do modelo não serve. O texto volta para ele corrigir.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidReply {
    #[error("the reply is empty")]
    Empty,
    #[error("the tool call does not match the format: {0}")]
    Malformed(String),
    #[error("{0}")]
    ToolName(#[from] ToolNameError),
}

/// Argumentos em JSON canônico: chaves ordenadas e sem espaços. Dois pedidos
/// iguais escritos de formas diferentes têm o mesmo texto e o mesmo hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arguments {
    json: String,
    hash: String,
}

/// Ação como o modelo a propôs, já validada na forma, mas ainda não autorizada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposedAction {
    pub tool: ToolName,
    pub arguments: Arguments,
}

/// Ação com a identidade dada pelo núcleo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub id: ActionId,
    pub task: TaskId,
    pub step: u32,
    pub proposal: ProposedAction,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawProposal {
    tool: String,
    arguments: Map<String, Value>,
}

impl Arguments {
    fn new(map: Map<String, Value>) -> Self {
        // O `Map` do serde_json é ordenado por chave enquanto o recurso
        // `preserve_order` estiver desligado; há teste para isso.
        let json = Value::Object(map).to_string();
        let mut hash = String::with_capacity(64);
        for byte in Sha256::digest(json.as_bytes()) {
            // Escrever em `String` não falha.
            let _ = write!(hash, "{byte:02x}");
        }
        Self { json, hash }
    }

    #[must_use]
    pub fn as_json(&self) -> &str {
        &self.json
    }

    /// SHA-256 do JSON canônico, em hexadecimal.
    #[must_use]
    pub fn hash(&self) -> &str {
        &self.hash
    }
}

impl ProposedAction {
    /// Lê `{"tool": ..., "arguments": {...}}`. Qualquer outro campo é recusado:
    /// o modelo não informa ID, risco nem aprovação.
    pub fn parse(json: &str) -> Result<Self, InvalidReply> {
        let raw: RawProposal = serde_json::from_str(json).map_err(|error| {
            InvalidReply::Malformed(error.to_string().chars().take(MAX_REASON_CHARS).collect())
        })?;
        Ok(Self {
            tool: raw.tool.parse()?,
            arguments: Arguments::new(raw.arguments),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> Result<ProposedAction, InvalidReply> {
        ProposedAction::parse(json)
    }

    #[test]
    fn equal_arguments_have_equal_text_and_hash() {
        let one = parse(r#"{"tool":"a","arguments":{"z":1,"b":{"y":2,"x":3}}}"#).unwrap();
        let two =
            parse(r#"{ "arguments": {"b": {"x": 3, "y": 2}, "z": 1}, "tool": "a" }"#).unwrap();
        assert_eq!(one, two);
        assert_eq!(one.arguments.as_json(), r#"{"b":{"x":3,"y":2},"z":1}"#);
    }

    #[test]
    fn hash_is_the_sha256_of_the_canonical_text() {
        let action = parse(r#"{"tool":"a","arguments":{}}"#).unwrap();
        // printf '{}' | sha256sum
        assert_eq!(
            action.arguments.hash(),
            "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a"
        );
    }

    #[test]
    fn rejects_fields_the_model_may_not_set() {
        for extra in ["id", "risk", "approved", "action_id"] {
            let json = format!(r#"{{"tool":"a","arguments":{{}},"{extra}":"x"}}"#);
            assert!(matches!(parse(&json), Err(InvalidReply::Malformed(_))));
        }
    }

    #[test]
    fn rejects_other_shapes() {
        for json in [
            "",
            "texto",
            "[]",
            r#"{"tool":"a"}"#,
            r#"{"arguments":{}}"#,
            r#"{"tool":"a","arguments":[]}"#,
            r#"{"tool":"a","arguments":"{}"}"#,
            r#"{"tool":1,"arguments":{}}"#,
            r#"{"tool":"a","tool":"b","arguments":{}}"#,
            r#"{"tool":"a","arguments":{}} {"tool":"b","arguments":{}}"#,
        ] {
            assert!(
                matches!(parse(json), Err(InvalidReply::Malformed(_))),
                "{json}"
            );
        }
    }

    #[test]
    fn rejects_invalid_tool_name() {
        assert_eq!(
            parse(r#"{"tool":"rm -rf","arguments":{}}"#),
            Err(InvalidReply::ToolName(ToolNameError::InvalidCharacter))
        );
    }

    #[test]
    fn the_reason_is_bounded_and_deep_nesting_does_not_crash() {
        let long = format!(r#"{{"{}":1}}"#, "x".repeat(10_000));
        let Err(InvalidReply::Malformed(reason)) = parse(&long) else {
            panic!("deveria recusar");
        };
        assert_eq!(reason.chars().count(), MAX_REASON_CHARS);

        let deep = format!(r#"{{"tool":"a","arguments":{{"a":{}"#, "[".repeat(100_000));
        assert!(parse(&deep).is_err());
    }
}
