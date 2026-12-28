//! Corpo do pedido ao `llama-server`.
//!
//! O Qwen2.5-Coder-7B não usa o formato nativo de ferramentas (medição M1 em
//! `docs/BACKLOG.md`), então as ferramentas vão nas instruções e um esquema
//! obriga a resposta a ser uma delas ou `{"answer": ...}`.

use jarvis_agent_core::{Message, ModelRequest, ToolSpec};
use serde_json::{Value, json};

const FORMAT: &str = "\nReply with one JSON object only.\n\
    To use a tool: {\"tool\": name, \"arguments\": {...}}\n\
    To finish: {\"answer\": text}\n\
    Tools:\n";

/// O nome da ferramenta cujo esquema não é JSON válido.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct InvalidSchema(pub(crate) String);

pub(crate) fn body(request: ModelRequest<'_>, temperature: f32) -> Result<String, InvalidSchema> {
    let schemas = request
        .tools
        .iter()
        .map(|tool| match serde_json::from_str(&tool.input_schema) {
            Ok(schema @ Value::Object(_)) => Ok((tool, schema)),
            _ => Err(InvalidSchema(tool.name.to_string())),
        })
        .collect::<Result<Vec<(&ToolSpec, Value)>, _>>()?;

    let mut format = FORMAT.to_owned();
    for (tool, schema) in &schemas {
        let line = json!({
            "name": tool.name.as_str(), "description": tool.description, "parameters": schema
        });
        format.push_str(&format!("{line}\n"));
    }
    let messages: Vec<Value> = request
        .messages
        .iter()
        .map(|message| render(message, &format))
        .collect();

    Ok(json!({
        "messages": messages,
        "temperature": temperature,
        "max_tokens": request.max_output_tokens,
        "stream": true,
        "stream_options": {"include_usage": true},
        "response_format": {
            "type": "json_schema",
            "json_schema": {"name": "reply", "strict": true, "schema": reply_schema(&schemas)}
        }
    })
    .to_string())
}

fn render(message: &Message, format: &str) -> Value {
    match message {
        Message::System(text) => json!({"role": "system", "content": format!("{text}{format}")}),
        Message::User(text) | Message::ToolResult { text, .. } => {
            json!({"role": "user", "content": text})
        }
        Message::ToolCall(proposal) => {
            let content = format!(
                r#"{{"tool":"{}","arguments":{}}}"#,
                proposal.tool,
                proposal.arguments.as_json()
            );
            json!({"role": "assistant", "content": content})
        }
    }
}

fn reply_schema(tools: &[(&ToolSpec, Value)]) -> Value {
    let mut options: Vec<Value> = tools
        .iter()
        .map(|(tool, schema)| {
            json!({
                "type": "object",
                "properties": {"tool": {"const": tool.name.as_str()}, "arguments": schema},
                "required": ["tool", "arguments"],
                "additionalProperties": false
            })
        })
        .collect();
    options.push(json!({
        "type": "object",
        "properties": {"answer": {"type": "string"}},
        "required": ["answer"],
        "additionalProperties": false
    }));
    json!({"anyOf": options})
}

#[cfg(test)]
mod tests {
    use super::*;
    use jarvis_agent_core::{ModelRole, ProposedAction};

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
