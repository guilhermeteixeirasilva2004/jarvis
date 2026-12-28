use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use jarvis_agent_adapters::{Live, LlamaServer, LlamaSettings, Retry};
use jarvis_agent_core::{
    CallLimits, CancelToken, Message, ModelError, ModelGateway, ModelReply, ModelRequest,
    ModelRole, ToolSpec,
};
use jarvis_kernel::{Clock, Timestamp};

pub enum Reply {
    Text(String),
    /// Fecha a conexão sem responder.
    Close,
    /// Segura a conexão até o cliente desistir. Cancela a tarefa, se pedido.
    Silence(Option<CancelToken>),
    /// Manda um pedaço, cancela a tarefa, espera o sinal, manda outro pedaço e
    /// segura a conexão até o cliente fechar.
    Midway(CancelToken, Receiver<()>),
}

fn part(content: &str) -> String {
    let content = serde_json::Value::from(content);
    format!("data: {{\"choices\":[{{\"delta\":{{\"content\":{content}}}}}]}}\n\n")
}

pub fn answer(content: &str) -> Reply {
    Reply::Text(format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n{}{}{}data: [DONE]\n\n",
        part(content),
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":7,\"completion_tokens\":2}}\n\n",
    ))
}

pub fn bad_request() -> Reply {
    Reply::Text("HTTP/1.1 400 Bad Request\r\ncontent-length: 0\r\n\r\n".to_owned())
}

pub fn props(model: &str, window: u32) -> Reply {
    Reply::Text(format!(
        "HTTP/1.1 200 OK\r\n\r\n{{\"model_path\":\"{model}\",\
         \"default_generation_settings\":{{\"n_ctx\":{window}}}}}"
    ))
}

pub fn unavailable(result: Result<ModelReply, ModelError>) -> bool {
    matches!(result, Err(ModelError::Unavailable(_)))
}

/// Atende uma conexão por resposta do roteiro e depois para de escutar.
pub struct FakeServer {
    address: SocketAddr,
    requests: Arc<Mutex<Vec<String>>>,
    disconnected: Receiver<()>,
}

impl FakeServer {
    pub fn start(replies: impl IntoIterator<Item = Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (sender, disconnected) = channel();
        let replies: Vec<Reply> = replies.into_iter().collect();
        let seen = Arc::clone(&requests);
        thread::spawn(move || {
            for reply in replies {
                let (mut stream, _) = listener.accept().unwrap();
                seen.lock().unwrap().push(read_request(&stream));
                respond(&mut stream, reply);
                let _ = sender.send(());
            }
        });
        Self {
            address,
            requests,
            disconnected,
        }
    }

    pub fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }

    pub fn wait_disconnect(&self) {
        self.disconnected
            .recv_timeout(Duration::from_secs(10))
            .expect("o cliente não fechou a conexão");
    }
}

fn read_request(stream: &TcpStream) -> String {
    let mut reader = BufReader::new(stream);
    let mut text = String::new();
    while !text.ends_with("\r\n\r\n") {
        assert_ne!(reader.read_line(&mut text).unwrap(), 0);
    }
    let length = text
        .to_lowercase()
        .lines()
        .find_map(|line| line.strip_prefix("content-length: ")?.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    text + &String::from_utf8(body).unwrap()
}

fn respond(stream: &mut TcpStream, reply: Reply) {
    match reply {
        Reply::Text(text) => stream.write_all(text.as_bytes()).unwrap(),
        Reply::Close => {}
        Reply::Silence(cancel) => {
            if let Some(cancel) = cancel {
                cancel.cancel();
            }
            // Em outra thread, para o servidor poder atender uma nova conexão.
            let mut stream = stream.try_clone().unwrap();
            thread::spawn(move || stream.read(&mut [0]));
        }
        Reply::Midway(cancel, resumed) => {
            let first = "HTTP/1.1 200 OK\r\n\r\n".to_owned() + &part("x");
            stream.write_all(first.as_bytes()).unwrap();
            cancel.cancel();
            resumed.recv().unwrap();
            let _ = stream.write_all(part("y").as_bytes());
            let _ = stream.read(&mut [0]);
        }
    }
}

/// Anda um pouco a cada consulta: o prazo vence sem o teste esperar de verdade.
struct SteppingClock(AtomicU64);

impl Clock for SteppingClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_millis(0)
    }

    fn monotonic(&self) -> Duration {
        Duration::from_secs(self.0.fetch_add(1, Ordering::Relaxed))
    }
}

pub struct Client {
    pub server: LlamaServer,
}

impl Client {
    pub fn new(server: &FakeServer) -> Self {
        let settings = LlamaSettings {
            address: server.address,
            connect_timeout: Duration::from_secs(5),
            request_timeout: Duration::from_secs(3_600),
            model: "teste".to_owned(),
            temperature: 0.0,
            window_tokens: 32_768,
            retry: Retry {
                attempts: 3,
                first_pause: Duration::ZERO,
            },
        };
        Self {
            server: LlamaServer::new(settings, Arc::new(SteppingClock(AtomicU64::new(0)))),
        }
    }

    /// Guarda o que apareceria na tela.
    pub fn watched(server: &FakeServer) -> (Self, Rc<RefCell<Vec<Live>>>) {
        let events = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&events);
        let client = Self::new(server).server;
        let server = client.watched_by(move |event| seen.borrow_mut().push(event.clone()));
        (Self { server }, events)
    }

    pub fn ask(&self) -> Result<ModelReply, ModelError> {
        self.ask_with(&CancelToken::default(), Duration::from_secs(3_600))
    }

    pub fn ask_with(
        &self,
        cancel: &CancelToken,
        time_left: Duration,
    ) -> Result<ModelReply, ModelError> {
        let messages = [
            Message::System("instruções".to_owned()),
            Message::User("pedido".to_owned()),
        ];
        let tools = [ToolSpec {
            name: "read_file".parse().unwrap(),
            description: "Read a file.".to_owned(),
            input_schema: "{\"type\":\"object\"}".to_owned(),
        }];
        self.server.complete(
            ModelRequest {
                role: ModelRole::Main,
                messages: &messages,
                tools: &tools,
                max_output_tokens: 100,
            },
            CallLimits { cancel, time_left },
        )
    }
}
