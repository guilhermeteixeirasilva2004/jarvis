use std::io::Read;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use jarvis_agent_core::{CallLimits, ModelError, ModelGateway, ModelReply, ModelRequest};
use jarvis_kernel::Clock;
use serde::Deserialize;

use crate::breaker::Breaker;
use crate::live::{Live, Reader};
use crate::stream::{self, Completion};
use crate::{request, request::InvalidSchema};

/// De quanto em quanto tempo a espera confere cancelamento e prazo.
const TICK: Duration = Duration::from_millis(50);
const CHECK_TIMEOUT: Duration = Duration::from_secs(5);
/// Folga para o prazo daqui vencer antes do prazo da conexão.
const GRACE: Duration = Duration::from_secs(1);
const MAX_PROPS_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone)]
pub struct LlamaSettings {
    pub address: SocketAddr,
    pub connect_timeout: Duration,
    pub request_timeout: Duration,
    /// Nome curto do modelo, usado como rótulo das métricas.
    pub model: String,
    pub temperature: f32,
    pub window_tokens: u32,
    pub retry: Retry,
}

#[derive(Debug, Clone, Copy)]
pub struct Retry {
    pub attempts: u32,
    /// Espera antes da segunda tentativa; dobra a cada nova.
    pub first_pause: Duration,
}

impl Default for Retry {
    fn default() -> Self {
        Self {
            attempts: 3,
            first_pause: Duration::from_millis(500),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    #[error("o llama-server não respondeu em {0}; ligue com `just modelo` ({1})")]
    Offline(SocketAddr, String),
    #[error("o llama-server está com o modelo {actual}, mas a configuração pede {expected}")]
    WrongModel { expected: PathBuf, actual: PathBuf },
    #[error("o llama-server abriu {actual} tokens de contexto, e o mínimo é {expected}")]
    SmallWindow { expected: u32, actual: u32 },
}

/// Com menos que isso, não cabem as instruções, as ferramentas e um arquivo.
const MIN_WINDOW: u32 = 16_384;

/// Cliente do `llama-server`. Só há um modelo carregado (ADR 016), então os
/// dois papéis usam o mesmo.
pub struct LlamaServer {
    settings: LlamaSettings,
    agent: ureq::Agent,
    clock: Arc<dyn Clock>,
    breaker: Mutex<Breaker>,
    watcher: Option<Watcher>,
}

/// Quem acompanha a resposta sendo escrita. Roda na thread do pedido.
type Watcher = Box<dyn Fn(&Live)>;

/// Por que uma tentativa falhou.
enum Failure {
    /// Vale tentar de novo: gerar texto não tem efeito colateral.
    Transient(String),
    Permanent(String),
    Cancelled,
}

/// Avisa a thread de leitura, ao sair de cena, que ninguém mais espera por ela.
struct AbandonOnDrop(Arc<AtomicBool>);

impl Drop for AbandonOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

enum Event {
    Text(String),
    Finished(Result<Completion, Failure>),
}

#[derive(Deserialize)]
struct Props {
    model_path: PathBuf,
    default_generation_settings: GenerationSettings,
}

#[derive(Deserialize)]
struct GenerationSettings {
    n_ctx: u32,
}

impl LlamaServer {
    pub fn new(settings: LlamaSettings, clock: Arc<dyn Clock>) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_connect(Some(settings.connect_timeout))
            .http_status_as_error(false)
            .max_redirects(0)
            // Uma conexão guardada pode já ter sido fechada pelo servidor, e
            // descobrir isso gastaria uma tentativa.
            .max_idle_connections(0)
            // Sem isto, uma variável como HTTP_PROXY tiraria o pedido da máquina.
            .proxy(None)
            .build()
            .new_agent();
        Self {
            settings,
            agent,
            clock,
            breaker: Mutex::default(),
            watcher: None,
        }
    }

    /// Chama `watcher` a cada pedaço das próximas respostas.
    #[must_use]
    pub fn watched_by(mut self, watcher: impl Fn(&Live) + 'static) -> Self {
        self.watcher = Some(Box::new(watcher));
        self
    }

    fn tell(&self, event: &Live) {
        if let Some(watcher) = &self.watcher {
            watcher(event);
        }
    }

    /// Confere se o servidor está de pé com o modelo esperado. Devolve a janela
    /// que vale: a configurada, ou a do servidor, que encolhe com pouca VRAM.
    pub fn check(&mut self, model: &Path) -> Result<u32, CheckError> {
        let address = self.settings.address;
        let props = self
            .props()
            .map_err(|reason| CheckError::Offline(address, reason))?;
        if props.model_path != model {
            return Err(CheckError::WrongModel {
                expected: model.to_owned(),
                actual: props.model_path,
            });
        }
        let expected = MIN_WINDOW.min(self.settings.window_tokens);
        let actual = props.default_generation_settings.n_ctx;
        if actual < expected {
            return Err(CheckError::SmallWindow { expected, actual });
        }
        self.settings.window_tokens = actual.min(self.settings.window_tokens);
        Ok(self.settings.window_tokens)
    }

    fn props(&self) -> Result<Props, String> {
        let response = self
            .agent
            .get(format!("http://{}/props", self.settings.address))
            .config()
            .timeout_global(Some(CHECK_TIMEOUT))
            .build()
            .call()
            .map_err(|error| error.to_string())?;
        if !response.status().is_success() {
            return Err(format!("status {}", response.status().as_u16()));
        }
        let body = response.into_body().into_reader().take(MAX_PROPS_BYTES);
        serde_json::from_reader(body).map_err(|error| error.to_string())
    }

    fn breaker(&self) -> MutexGuard<'_, Breaker> {
        match self.breaker.lock() {
            Ok(breaker) => breaker,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn with_retries(&self, body: &str, limits: CallLimits<'_>) -> Result<Completion, Failure> {
        let started = self.clock.monotonic();
        let left = || {
            limits
                .time_left
                .saturating_sub(self.clock.monotonic().saturating_sub(started))
        };
        let mut pause = self.settings.retry.first_pause;
        let mut attempt = 1;
        loop {
            let budget = left().min(self.settings.request_timeout);
            match self.attempt(body, budget, limits) {
                Err(Failure::Transient(reason)) if attempt < self.settings.retry.attempts => {
                    tracing::warn!(attempt, reason, "inference attempt failed");
                    self.pause(pause.min(left()), limits)?;
                    if left().is_zero() {
                        return Err(Failure::Permanent(reason));
                    }
                    attempt += 1;
                    pause *= 2;
                }
                result => return result,
            }
        }
    }

    fn pause(&self, total: Duration, limits: CallLimits<'_>) -> Result<(), Failure> {
        let started = self.clock.monotonic();
        while self.clock.monotonic().saturating_sub(started) < total {
            if limits.cancel.is_cancelled() {
                return Err(Failure::Cancelled);
            }
            thread::sleep(TICK.min(total));
        }
        Ok(())
    }

    /// A leitura roda em outra thread porque pode ficar muito tempo parada
    /// enquanto o servidor lê o contexto. Assim o cancelamento responde na hora.
    /// Abandonada, ela fecha a conexão no próximo pedaço de texto ou no prazo, e
    /// o servidor para de gerar.
    fn attempt(
        &self,
        body: &str,
        budget: Duration,
        limits: CallLimits<'_>,
    ) -> Result<Completion, Failure> {
        self.tell(&Live::Started);
        let mut reader = Reader::default();
        let mut first = true;
        let (sender, events) = mpsc::sync_channel(64);
        let started = self.clock.monotonic();
        let post = self
            .agent
            .post(format!(
                "http://{}/v1/chat/completions",
                self.settings.address
            ))
            .config()
            .timeout_global(Some(budget + GRACE))
            .build()
            .header("content-type", "application/json");
        let body = body.to_owned();
        let abandoned = Arc::new(AtomicBool::new(false));
        let _guard = AbandonOnDrop(Arc::clone(&abandoned));
        thread::Builder::new()
            .name("inference".to_owned())
            .spawn(move || {
                let result = perform(post, &body, &sender, &abandoned);
                // Se ninguém mais escuta, o envio falha e não há o que fazer.
                let _ = sender.send(Event::Finished(result));
            })
            .map_err(|error| Failure::Transient(error.to_string()))?;
        loop {
            if limits.cancel.is_cancelled() {
                return Err(Failure::Cancelled);
            }
            let elapsed = self.clock.monotonic().saturating_sub(started);
            if elapsed >= budget {
                return Err(Failure::Permanent("timed out".to_owned()));
            }
            match events.recv_timeout(TICK) {
                Ok(Event::Text(text)) => {
                    if std::mem::take(&mut first) {
                        metrics::histogram!("jarvis_llm_ttft_seconds", "model" => self.label())
                            .record(elapsed.as_secs_f64());
                    }
                    if let Some(event) = reader.push(&text) {
                        self.tell(&event);
                    }
                }
                Ok(Event::Finished(result)) => {
                    if let Ok(completion) = &result {
                        self.tell(&Live::Finished {
                            reading: completion.prompt_per_second,
                            writing: completion.generated_per_second,
                        });
                    }
                    return result;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(Failure::Transient("the reader stopped".to_owned()));
                }
            }
        }
    }

    fn label(&self) -> String {
        self.settings.model.clone()
    }

    fn record(&self, result: &Result<Completion, Failure>) {
        let outcome = match result {
            Ok(_) => "ok",
            Err(Failure::Cancelled) => "cancelled",
            Err(Failure::Transient(_) | Failure::Permanent(_)) => "error",
        };
        metrics::counter!(
            "jarvis_llm_requests_total", "model" => self.label(), "result" => outcome
        )
        .increment(1);
        let Ok(completion) = result else { return };
        let usage = completion.usage;
        for (direction, tokens) in [
            ("input", usage.input_tokens),
            ("output", usage.output_tokens),
        ] {
            metrics::counter!(
                "jarvis_llm_tokens_total", "model" => self.label(), "direction" => direction
            )
            .increment(tokens.into());
        }
        for (phase, speed) in [
            ("prompt", completion.prompt_per_second),
            ("generation", completion.generated_per_second),
        ] {
            if let Some(speed) = speed {
                metrics::histogram!(
                    "jarvis_llm_tokens_per_second", "model" => self.label(), "phase" => phase
                )
                .record(speed);
            }
        }
        let used = f64::from(usage.input_tokens) + f64::from(usage.output_tokens);
        metrics::histogram!("jarvis_llm_context_ratio", "model" => self.label())
            .record(used / f64::from(self.settings.window_tokens.max(1)));
    }
}

impl ModelGateway for LlamaServer {
    fn complete(
        &self,
        request: ModelRequest<'_>,
        limits: CallLimits<'_>,
    ) -> Result<ModelReply, ModelError> {
        let body =
            request::body(request, self.settings.temperature).map_err(|InvalidSchema(tool)| {
                ModelError::Unavailable(format!("tool `{tool}` has an invalid schema"))
            })?;
        if self.breaker().is_open(self.clock.monotonic()) {
            return Err(ModelError::Unavailable(
                "too many recent failures".to_owned(),
            ));
        }
        let result = self.with_retries(&body, limits);
        self.record(&result);
        match result {
            Ok(completion) => {
                self.breaker().succeeded();
                Ok(ModelReply {
                    output: stream::interpret(completion.content),
                    usage: completion.usage,
                })
            }
            Err(Failure::Cancelled) => Err(ModelError::Cancelled),
            Err(Failure::Transient(reason) | Failure::Permanent(reason)) => {
                self.breaker().failed(self.clock.monotonic());
                Err(ModelError::Unavailable(reason))
            }
        }
    }
}

fn perform(
    post: ureq::RequestBuilder<ureq::typestate::WithBody>,
    body: &str,
    events: &SyncSender<Event>,
    abandoned: &AtomicBool,
) -> Result<Completion, Failure> {
    let response = post
        .send(body)
        .map_err(|error| Failure::Transient(error.to_string()))?;
    let status = response.status();
    if !status.is_success() {
        let reason = format!("status {}", status.as_u16());
        return Err(if status.is_server_error() {
            Failure::Transient(reason)
        } else {
            Failure::Permanent(reason)
        });
    }
    stream::read(response.into_body().into_reader(), |text| {
        // Se ninguém mais escuta, o envio falha e a leitura para.
        !abandoned.load(Ordering::Relaxed) && events.send(Event::Text(text.to_owned())).is_ok()
    })
    .map_err(Failure::Transient)
}
