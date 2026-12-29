//! O protocolo MCP, só o que é preciso para listar e chamar ferramentas. Há duas
//! épocas: até 2025-11-25 a conversa começa com `initialize`; desde 2026-07-28,
//! cada pedido diz a versão que usa.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::wire::{Broken, Wait, Wire};

const MODERN: &str = "2026-07-28";
const LEGACY: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const UNSUPPORTED_VERSION: i64 = -32_022;
const METHOD_NOT_FOUND: i64 = -32_601;
/// Um servidor antigo pode ignorar a primeira pergunta em vez de recusar.
const PROBE: Duration = Duration::from_secs(5);
const MAX_PAGES: usize = 10;
/// Avisos que o servidor pode mandar antes de responder um pedido.
const MAX_NOTICES: usize = 1_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Failure {
    Broken(Broken),
    /// O servidor recusou o pedido, mas continua de pé.
    Refused(String),
}

impl From<Broken> for Failure {
    fn from(broken: Broken) -> Self {
        Self::Broken(broken)
    }
}

/// O que `tools/call` devolveu.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Answer {
    pub(super) text: String,
    pub(super) is_error: bool,
}

pub(super) struct Session {
    wire: Wire,
    is_modern: bool,
    next_id: i64,
}

fn text_of(value: Option<&Value>) -> &str {
    value.and_then(Value::as_str).unwrap_or_default()
}

fn supports(versions: Option<&Value>, wanted: &[&str]) -> bool {
    versions
        .and_then(Value::as_array)
        .is_some_and(|all| all.iter().any(|one| wanted.contains(&text_of(Some(one)))))
}

fn client() -> Value {
    json!({"name": "jarvis", "version": env!("CARGO_PKG_VERSION")})
}

impl Session {
    pub(super) fn open(wire: Wire, wait: Wait<'_>) -> Result<Self, (Failure, String)> {
        let mut session = Self {
            wire,
            is_modern: true,
            next_id: 1,
        };
        match session.greet(wait) {
            Ok(()) => Ok(session),
            Err(failure) => Err((failure, session.wire.last_error())),
        }
    }

    fn greet(&mut self, wait: Wait<'_>) -> Result<(), Failure> {
        let probe = Wait {
            deadline: wait.deadline.min(Instant::now() + PROBE),
            ..wait
        };
        let id = self.ask("server/discover", json!({}))?;
        let versions = match self.reply(id, probe) {
            Ok(Ok(found)) => found.get("supportedVersions").cloned(),
            Ok(Err(error))
                if error.get("code").and_then(Value::as_i64) == Some(UNSUPPORTED_VERSION) =>
            {
                error.pointer("/data/supported").cloned()
            }
            Ok(Err(_)) | Err(Broken::TimedOut) => None,
            Err(broken) => return Err(broken.into()),
        };
        if supports(versions.as_ref(), &[MODERN]) {
            return Ok(());
        }
        if versions.is_some() && !supports(versions.as_ref(), LEGACY) {
            return Err(Failure::Refused("unknown protocol version".to_owned()));
        }
        self.is_modern = false;
        let offer = json!({
            "protocolVersion": LEGACY.first(),
            "capabilities": {},
            "clientInfo": client(),
        });
        let found = self.request("initialize", offer, wait)?;
        if !LEGACY.contains(&text_of(found.get("protocolVersion"))) {
            return Err(Failure::Refused("unknown protocol version".to_owned()));
        }
        let ready = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        Ok(self.wire.send(&ready)?)
    }

    /// Todas as ferramentas, como o servidor as descreve.
    pub(super) fn tools(&mut self, wait: Wait<'_>) -> Result<Vec<Value>, Failure> {
        let mut tools = Vec::new();
        let mut params = json!({});
        for _ in 0..MAX_PAGES {
            let page = self.request("tools/list", params, wait)?;
            let Some(Value::Array(found)) = page.get("tools") else {
                return Err(Broken::Invalid.into());
            };
            tools.extend(found.iter().cloned());
            match page.get("nextCursor").and_then(Value::as_str) {
                Some(cursor) => params = json!({"cursor": cursor}),
                None => return Ok(tools),
            }
        }
        Err(Broken::Invalid.into())
    }

    pub(super) fn call(
        &mut self,
        tool: &str,
        arguments: &Value,
        wait: Wait<'_>,
    ) -> Result<Answer, Failure> {
        let params = json!({"name": tool, "arguments": arguments});
        let result = self.request("tools/call", params, wait)?;
        if text_of(result.get("resultType")) == "input_required" {
            return Err(Failure::Refused(
                "the tool asked the user for more data, which is not supported".to_owned(),
            ));
        }
        let mut text = String::new();
        for part in result
            .get("content")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            match text_of(part.get("type")) {
                "text" => text.push_str(text_of(part.get("text"))),
                _ => text.push_str("[content that is not text was omitted]"),
            }
            text.push('\n');
        }
        if text.trim().is_empty() {
            text = result.get("structuredContent").map_or_else(
                || "the tool returned nothing\n".to_owned(),
                |data| format!("{data}\n"),
            );
        }
        Ok(Answer {
            text,
            is_error: result.get("isError").and_then(Value::as_bool) == Some(true),
        })
    }

    pub(super) fn is_closed(&self) -> bool {
        self.wire.is_closed()
    }

    fn request(&mut self, method: &str, params: Value, wait: Wait<'_>) -> Result<Value, Failure> {
        let id = self.ask(method, params)?;
        self.reply(id, wait)?.map_err(|error| {
            let text = text_of(error.get("message"));
            Failure::Refused(text.chars().take(300).collect())
        })
    }

    fn ask(&mut self, method: &str, mut params: Value) -> Result<i64, Broken> {
        let id = self.next_id;
        self.next_id += 1;
        if self.is_modern
            && let Some(params) = params.as_object_mut()
        {
            params.insert(
                "_meta".to_owned(),
                json!({
                    "io.modelcontextprotocol/protocolVersion": MODERN,
                    "io.modelcontextprotocol/clientInfo": client(),
                    "io.modelcontextprotocol/clientCapabilities": {},
                }),
            );
        }
        self.wire
            .send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        Ok(id)
    }

    /// A resposta de `id`: o resultado, ou o erro que o servidor deu.
    fn reply(&self, id: i64, wait: Wait<'_>) -> Result<Result<Value, Value>, Broken> {
        for _ in 0..MAX_NOTICES {
            let message = self.wire.receive(wait)?;
            let from = message.get("id").cloned();
            if let Some(method) = message.get("method") {
                // O Jarvis não oferece nada ao servidor: nem modelo, nem arquivos.
                if let Some(from) = from {
                    self.wire
                        .send(&answer_server(&from, text_of(Some(method))))?;
                }
                continue;
            }
            // Uma resposta atrasada de um pedido que já desistimos de esperar.
            if from.as_ref().and_then(Value::as_i64) != Some(id) {
                continue;
            }
            return match (message.get("result"), message.get("error")) {
                (Some(result), None) => Ok(Ok(result.clone())),
                (None, Some(error)) => Ok(Err(error.clone())),
                _ => Err(Broken::Invalid),
            };
        }
        Err(Broken::Invalid)
    }
}

fn answer_server(id: &Value, method: &str) -> Value {
    if method == "ping" {
        json!({"jsonrpc": "2.0", "id": id, "result": {}})
    } else {
        let error = json!({"code": METHOD_NOT_FOUND, "message": "not supported"});
        json!({"jsonrpc": "2.0", "id": id, "error": error})
    }
}
