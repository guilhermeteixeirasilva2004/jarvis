//! Leitura da resposta em partes (SSE) do `llama-server`.

use std::io::{BufRead, BufReader, Read};

use jarvis_agent_core::{ModelOutput, Usage};
use serde::Deserialize;
use serde_json::Value;

/// Teto da resposta inteira, muito acima do que cabe em `max_tokens`.
const MAX_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Completion {
    pub(crate) content: String,
    pub(crate) usage: Usage,
    pub(crate) prompt_per_second: Option<f64>,
    pub(crate) generated_per_second: Option<f64>,
}

#[derive(Deserialize)]
struct Chunk {
    #[serde(default)]
    choices: Vec<Choice>,
    usage: Option<ChunkUsage>,
    timings: Option<Timings>,
    error: Option<Value>,
}

#[derive(Deserialize)]
struct Choice {
    #[serde(default)]
    delta: Delta,
    finish_reason: Option<String>,
}

#[derive(Deserialize, Default)]
struct Delta {
    content: Option<String>,
}

#[derive(Deserialize)]
struct ChunkUsage {
    prompt_tokens: u32,
    completion_tokens: u32,
}

#[derive(Deserialize)]
struct Timings {
    prompt_per_second: Option<f64>,
    predicted_per_second: Option<f64>,
}

/// Lê até o fim. `on_text` recebe cada pedaço de texto e devolve `false`
/// para abandonar a leitura.
pub(crate) fn read(
    reader: impl Read,
    mut on_text: impl FnMut(&str) -> bool,
) -> Result<Completion, String> {
    let mut lines = BufReader::new(reader.take(MAX_BYTES));
    let mut completion = Completion::default();
    let mut finished = false;
    let mut line = String::new();
    loop {
        line.clear();
        let size = lines.read_line(&mut line).map_err(|e| e.to_string())?;
        if size == 0 {
            break;
        }
        let Some(data) = line.trim_end().strip_prefix("data: ") else {
            continue;
        };
        if data == "[DONE]" {
            break;
        }
        let chunk: Chunk =
            serde_json::from_str(data).map_err(|error| format!("unexpected chunk: {error}"))?;
        if chunk.error.is_some() {
            return Err("the server reported an error".to_owned());
        }
        for choice in chunk.choices {
            finished |= choice.finish_reason.is_some();
            if let Some(text) = choice.delta.content.filter(|text| !text.is_empty()) {
                completion.content.push_str(&text);
                if !on_text(&text) {
                    return Err("abandoned".to_owned());
                }
            }
        }
        if let Some(usage) = chunk.usage {
            completion.usage = Usage {
                input_tokens: usage.prompt_tokens,
                output_tokens: usage.completion_tokens,
            };
        }
        if let Some(timings) = chunk.timings {
            completion.prompt_per_second = timings.prompt_per_second;
            completion.generated_per_second = timings.predicted_per_second;
        }
    }
    if finished {
        Ok(completion)
    } else {
        Err("the reply ended before it was complete".to_owned())
    }
}

/// `{"answer": texto}` é a resposta final. O resto segue como chamada de
/// ferramenta, e o núcleo decide se ela é válida.
pub(crate) fn interpret(content: String) -> ModelOutput {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Answer {
        answer: String,
    }
    match serde_json::from_str::<Answer>(&content) {
        Ok(Answer { answer }) => ModelOutput::Text(answer),
        Err(_) => ModelOutput::ToolCall { json: content },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const END: &str = "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n";

    fn part(text: &str) -> String {
        let text = Value::from(text);
        format!("data: {{\"choices\":[{{\"delta\":{{\"content\":{text}}}}}]}}\n\n")
    }

    #[test]
    fn joins_the_parts_and_keeps_the_numbers() {
        let last = "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":7,\"completion_tokens\":2},\
                    \"timings\":{\"prompt_per_second\":600.0,\"predicted_per_second\":40.0}}\n";
        let text = [
            &part("olá "),
            &part("você"),
            ": comentário\n",
            END,
            last,
            "data: [DONE]\n",
        ];
        let completion = read(text.concat().as_bytes(), |_| true).unwrap();
        assert_eq!(completion.content, "olá você");
        assert_eq!(completion.usage.input_tokens, 7);
        assert_eq!(completion.usage.output_tokens, 2);
        assert_eq!(completion.generated_per_second, Some(40.0));
    }

    #[test]
    fn an_incomplete_or_broken_stream_is_an_error() {
        for text in [
            String::new(),
            part("metade"),
            "data: {\"choices\":[{\n".to_owned(),
            "data: {\"error\":{\"message\":\"x\"}}\n".to_owned(),
            part("x") + "data: [DONE]\n",
        ] {
            assert!(read(text.as_bytes(), |_| true).is_err(), "{text}");
        }
        assert!(read(&b"data: \xff\xfe\n"[..], |_| true).is_err());
    }

    #[test]
    fn stops_reading_when_told_to() {
        let text = part("a") + &part("b") + END;
        assert_eq!(
            read(text.as_bytes(), |_| false),
            Err("abandoned".to_owned())
        );
    }

    #[test]
    fn only_a_pure_answer_is_text() {
        assert_eq!(
            interpret(r#"{"answer":"oi"}"#.to_owned()),
            ModelOutput::Text("oi".to_owned())
        );
        for other in [
            r#"{"tool":"a","arguments":{}}"#,
            r#"{"answer":"oi","tool":"a"}"#,
            r#"{"answer":1}"#,
            r#"{"answer":"cort"#,
            "oi",
        ] {
            assert_eq!(
                interpret(other.to_owned()),
                ModelOutput::ToolCall {
                    json: other.to_owned()
                }
            );
        }
    }
}
