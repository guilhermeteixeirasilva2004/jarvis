//! Corpo do pedido ao `llama-server`.
//!
//! O Qwen2.5-Coder-7B não usa o formato nativo de ferramentas (medição M1 em
//! `docs/BACKLOG.md`), então as ferramentas vão nas instruções e um esquema
//! obriga a resposta a ser uma delas ou `{"answer": ...}`.

use std::fmt::Write;

use jarvis_agent_core::{Message, ModelRequest, ToolSpec};
use serde::Serialize;
use serde_json::value::RawValue;

const FORMAT: &str = "\nReply with one JSON object only.\n\
    To use a tool: {\"tool\": name, \"arguments\": {...}}\n\
    To finish: {\"answer\": text}\n\
    Tools:\n";

/// O nome da ferramenta cujo esquema não é um objeto JSON.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct InvalidSchema(pub(crate) String);

// O corpo usa structs, e não `json!`, porque a ordem dos campos importa: o
// servidor obriga o modelo a escrever na ordem do esquema, e o `Map` do
// serde_json ordenaria tudo por nome.

#[derive(Serialize)]
struct Body<'a> {
    messages: Vec<Line>,
    temperature: f32,
    max_tokens: u32,
    stream: bool,
    stream_options: StreamOptions,
    response_format: ResponseFormat<'a>,
}

#[derive(Serialize)]
struct Line {
    role: &'static str,
    content: String,
}

#[derive(Serialize)]
struct StreamOptions {
    include_usage: bool,
}

#[derive(Serialize)]
struct ResponseFormat<'a> {
    r#type: &'static str,
    json_schema: NamedSchema<'a>,
}

#[derive(Serialize)]
struct NamedSchema<'a> {
    name: &'static str,
    strict: bool,
    schema: ReplySchema<'a>,
}

#[derive(Serialize)]
struct ReplySchema<'a> {
    #[serde(rename = "anyOf")]
    options: Vec<ObjectSchema<ReplyFields<'a>>>,
}

#[derive(Serialize)]
struct ObjectSchema<P> {
    r#type: &'static str,
    properties: P,
    required: &'static [&'static str],
    #[serde(rename = "additionalProperties")]
    additional_properties: bool,
}

#[derive(Serialize)]
#[serde(untagged)]
enum ReplyFields<'a> {
    Call {
        tool: Constant<'a>,
        arguments: &'a RawValue,
    },
    Answer {
        answer: Text,
    },
}

#[derive(Serialize)]
struct Constant<'a> {
    r#const: &'a str,
}

#[derive(Serialize)]
struct Text {
    r#type: &'static str,
}

/// Ferramenta como aparece nas instruções.
#[derive(Serialize)]
struct Listed<'a> {
    name: &'a str,
    description: &'a str,
    parameters: &'a RawValue,
}

pub(crate) fn body(request: ModelRequest<'_>, temperature: f32) -> Result<String, InvalidSchema> {
    let mut format = FORMAT.to_owned();
    let mut options = Vec::with_capacity(request.tools.len() + 1);
    for tool in request.tools {
        let parameters = schema_of(tool)?;
        let listed = Listed {
            name: tool.name.as_str(),
            description: &tool.description,
            parameters,
        };
        // Escrever em `String` não falha.
        let _ = writeln!(format, "{}", to_json(&listed, tool)?);
        options.push(object(
            ReplyFields::Call {
                tool: Constant {
                    r#const: tool.name.as_str(),
                },
                arguments: parameters,
            },
            &["tool", "arguments"],
        ));
    }
    options.push(object(
        ReplyFields::Answer {
            answer: Text { r#type: "string" },
        },
        &["answer"],
    ));
    let body = Body {
        messages: request
            .messages
            .iter()
            .map(|message| render(message, &format))
            .collect(),
        temperature,
        max_tokens: request.max_output_tokens,
        stream: true,
        stream_options: StreamOptions {
            include_usage: true,
        },
        response_format: ResponseFormat {
            r#type: "json_schema",
            json_schema: NamedSchema {
                name: "reply",
                strict: true,
                schema: ReplySchema { options },
            },
        },
    };
    serde_json::to_string(&body).map_err(|error| InvalidSchema(error.to_string()))
}

fn schema_of(tool: &ToolSpec) -> Result<&RawValue, InvalidSchema> {
    serde_json::from_str::<&RawValue>(&tool.input_schema)
        .ok()
        .filter(|schema| schema.get().starts_with('{'))
        .ok_or_else(|| InvalidSchema(tool.name.to_string()))
}

fn to_json(value: &impl Serialize, tool: &ToolSpec) -> Result<String, InvalidSchema> {
    serde_json::to_string(value).map_err(|_| InvalidSchema(tool.name.to_string()))
}

const fn object<P>(properties: P, required: &'static [&'static str]) -> ObjectSchema<P> {
    ObjectSchema {
        r#type: "object",
        properties,
        required,
        additional_properties: false,
    }
}

fn render(message: &Message, format: &str) -> Line {
    let (role, content) = match message {
        Message::System(text) => ("system", format!("{text}{format}")),
        Message::User(text) | Message::ToolResult { text, .. } => ("user", text.clone()),
        // No mesmo formato que o esquema obriga, para o modelo reconhecer.
        Message::Answer(text) => (
            "assistant",
            serde_json::json!({ "answer": text }).to_string(),
        ),
        Message::ToolCall(proposal) => (
            "assistant",
            format!(
                r#"{{"tool":"{}","arguments":{}}}"#,
                proposal.tool,
                proposal.arguments.as_json()
            ),
        ),
    };
    Line { role, content }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jarvis_agent_core::{ModelRole, ProposedAction};
    use serde_json::{Value, json};

    fn tool(schema: &str) -> ToolSpec {
        ToolSpec {
            name: "read_file".parse().unwrap(),
            description: "Read a \"text\" file.".to_owned(),
            input_schema: schema.to_owned(),
        }
    }

    fn built(messages: &[Message], tools: &[ToolSpec]) -> Result<Value, InvalidSchema> {
        let request = ModelRequest {
            role: ModelRole::Main,
            messages,
            tools,
            max_output_tokens: 9,
        };
        body(request, 0.5).map(|text| serde_json::from_str(&text).unwrap())
    }

    #[test]
    fn the_schema_allows_each_tool_or_an_answer() {
        let body = built(&[], &[tool(r#"{"type":"object"}"#)]).unwrap();
        let options = &body["response_format"]["json_schema"]["schema"]["anyOf"];
        assert_eq!(options.as_array().unwrap().len(), 2);
        assert_eq!(options[0]["properties"]["tool"]["const"], "read_file");
        assert_eq!(options[0]["properties"]["arguments"]["type"], "object");
        assert_eq!(options[1]["required"][0], "answer");
        assert_eq!(
            (&body["max_tokens"], &body["temperature"]),
            (&json!(9), &json!(0.5))
        );
    }

    /// O servidor obriga o modelo a escrever os campos na ordem do esquema. Em
    /// ordem alfabética, `arguments` viria antes de `tool` e o 7B desistia de
    /// usar ferramentas.
    #[test]
    fn schemas_keep_the_order_the_model_should_write() {
        let schema = r#"{"type":"object","properties":{"path":{},"old":{},"new":{}}}"#;
        let tools = [tool(schema)];
        let request = ModelRequest {
            role: ModelRole::Main,
            messages: &[Message::System(String::new())],
            tools: &tools,
            max_output_tokens: 9,
        };
        let text = body(request, 0.0).unwrap();
        let option =
            format!(r#""properties":{{"tool":{{"const":"read_file"}},"arguments":{schema}}}"#);
        assert!(text.contains(&option), "{text}");
        let listed = format!(r#""parameters":{schema}}}"#).replace('"', "\\\"");
        assert!(text.contains(&listed), "{text}");
    }

    #[test]
    fn messages_keep_their_roles_and_calls_their_format() {
        let call = r#"{"tool":"read_file","arguments":{"path":"a\"b"}}"#;
        let messages = [
            Message::System("S".to_owned()),
            Message::User("pedido".to_owned()),
            Message::ToolCall(ProposedAction::parse(call).unwrap()),
            Message::ToolResult {
                tool: "read_file".parse().unwrap(),
                text: "conteúdo".to_owned(),
            },
        ];
        let body = built(&messages, &[tool("{}")]).unwrap();
        let roles: Vec<&str> = body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|message| message["role"].as_str().unwrap())
            .collect();
        assert_eq!(roles, ["system", "user", "assistant", "user"]);
        let system = body["messages"][0]["content"].as_str().unwrap();
        assert!(system.starts_with("S\nReply with one JSON object only."));
        assert!(system.contains(r#""name":"read_file""#));
        assert_eq!(body["messages"][2]["content"], call);
    }

    #[test]
    fn a_broken_tool_schema_is_reported() {
        for schema in ["", "[]", "{"] {
            let result = built(&[], &[tool(schema)]);
            assert_eq!(result, Err(InvalidSchema("read_file".to_owned())));
        }
    }
}
