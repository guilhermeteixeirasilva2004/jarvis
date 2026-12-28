//! O cliente contra um servidor HTTP falso, em uma porta local.

#[cfg(test)]
mod support;

use std::path::Path;
use std::sync::mpsc::channel;
use std::time::Duration;

use jarvis_agent_adapters::{CheckError, Live};
use jarvis_agent_core::{CancelToken, ModelError, ModelOutput, ProposedAction};
use support::{Client, FakeServer, Reply, answer, bad_request, props, unavailable};

const MINUTE: Duration = Duration::from_secs(60);

#[test]
fn an_answer_comes_with_its_token_count() {
    let server = FakeServer::start([answer(r#"{"answer":"olá"}"#)]);
    let reply = Client::new(&server).ask().unwrap();
    assert_eq!(reply.output, ModelOutput::Text("olá".to_owned()));
    assert_eq!(
        (reply.usage.input_tokens, reply.usage.output_tokens),
        (7, 2)
    );

    let request = &server.requests()[0];
    assert!(request.starts_with("POST /v1/chat/completions HTTP/1.1\r\n"));
    let body = request.split_once("\r\n\r\n").unwrap().1;
    let body: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(body["response_format"]["type"], "json_schema");
    assert_eq!(body["messages"][1]["content"], "pedido");
}

#[test]
fn a_tool_call_reaches_the_core_intact() {
    let call = r#"{"tool":"read_file","arguments":{"path":"a"}}"#;
    let server = FakeServer::start([answer(call)]);
    let reply = Client::new(&server).ask().unwrap();
    let ModelOutput::ToolCall { json } = reply.output else {
        panic!("esperava uma ferramenta");
    };
    assert!(ProposedAction::parse(&json).is_ok());
}

#[test]
fn a_reply_cut_by_the_token_limit_is_left_for_the_core_to_reject() {
    let server = FakeServer::start([answer(r#"{"tool":"read_file","argum"#)]);
    let ModelOutput::ToolCall { json } = Client::new(&server).ask().unwrap().output else {
        panic!("não é uma resposta final");
    };
    assert!(ProposedAction::parse(&json).is_err());
}

#[test]
fn temporary_failures_are_retried() {
    let cut = Reply::Text("HTTP/1.1 200 OK\r\n\r\ndata: {\"choices\":[]}\n".to_owned());
    let busy = Reply::Text("HTTP/1.1 503 Loading\r\ncontent-length: 0\r\n\r\n".to_owned());
    let server = FakeServer::start([busy, cut, answer(r#"{"answer":"ok"}"#)]);
    assert!(Client::new(&server).ask().is_ok());
    assert_eq!(server.requests().len(), 3);
}

#[test]
fn gives_up_after_the_last_attempt() {
    let server = FakeServer::start([Reply::Close, Reply::Close, Reply::Close, Reply::Close]);
    assert!(unavailable(Client::new(&server).ask()));
    assert_eq!(server.requests().len(), 3);
}

#[test]
fn a_refused_request_is_not_repeated() {
    let server = FakeServer::start([bad_request(), bad_request()]);
    assert!(unavailable(Client::new(&server).ask()));
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn stops_calling_after_repeated_failures() {
    let server = FakeServer::start((0..5).map(|_| bad_request()));
    let client = Client::new(&server);
    for _ in 0..5 {
        assert!(unavailable(client.ask()));
    }
    assert_eq!(server.requests().len(), 3);
}

#[test]
fn cancelling_does_not_wait_for_the_server() {
    // O servidor recebe o pedido, cancela a tarefa e nunca responde.
    let cancel = CancelToken::default();
    let server = FakeServer::start([Reply::Silence(Some(cancel.clone()))]);
    let result = Client::new(&server).ask_with(&cancel, 10 * MINUTE);
    assert_eq!(result, Err(ModelError::Cancelled));
}

#[test]
fn cancelling_midway_closes_the_connection() {
    let cancel = CancelToken::default();
    let (resume, resumed) = channel();
    let server = FakeServer::start([Reply::Midway(cancel.clone(), resumed)]);
    let result = Client::new(&server).ask_with(&cancel, 10 * MINUTE);
    assert_eq!(result, Err(ModelError::Cancelled));
    // O servidor manda mais um pedaço e espera o cliente fechar a conexão.
    resume.send(()).unwrap();
    server.wait_disconnect();
}

#[test]
fn a_silent_server_costs_at_most_the_time_left() {
    let server = FakeServer::start([Reply::Silence(None)]);
    let result = Client::new(&server).ask_with(&CancelToken::default(), MINUTE);
    assert_eq!(result, Err(ModelError::Unavailable("timed out".to_owned())));
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn check_compares_model_and_window() {
    let server = FakeServer::start([
        props("/m/certo.gguf", 65_536),
        props("/m/certo.gguf", 16_384),
        props("/m/outro.gguf", 32_768),
        props("/m/certo.gguf", 16_383),
        Reply::Close,
    ]);
    let mut client = Client::new(&server);
    let expected = Path::new("/m/certo.gguf");
    assert_eq!(client.server.check(expected).unwrap(), 32_768);
    // Com pouca VRAM, o servidor abre com menos, e o Jarvis se adapta.
    assert_eq!(client.server.check(expected).unwrap(), 16_384);
    let result = client.server.check(expected);
    assert!(matches!(result, Err(CheckError::WrongModel { .. })));
    let result = client.server.check(expected);
    assert!(matches!(result, Err(CheckError::SmallWindow { .. })));
    let result = client.server.check(expected);
    assert!(matches!(result, Err(CheckError::Offline(..))));
}

#[test]
fn the_reply_can_be_watched_and_each_attempt_starts_over() {
    let server = FakeServer::start([Reply::Close, answer(r#"{"answer":"olá"}"#)]);
    let (client, events) = Client::watched(&server);
    assert_eq!(
        client.ask().unwrap().output,
        ModelOutput::Text("olá".to_owned())
    );
    assert_eq!(
        *events.borrow(),
        [
            Live::Started,
            Live::Started,
            Live::Answer("olá".to_owned()),
            Live::Finished {
                reading: None,
                writing: None
            },
        ]
    );
}
