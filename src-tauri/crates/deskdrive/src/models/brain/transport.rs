//! Shared transport for model streams. Dropping a stream drops its producer and socket.
use std::{future::Future, io, net::SocketAddr, time::Duration};

use futures::{
    FutureExt, SinkExt, StreamExt, TryStreamExt,
    io::{AsyncBufReadExt, AsyncReadExt},
    stream,
};
use reqwest::{
    Client, RequestBuilder,
    header::{CONTENT_TYPE, HeaderMap, HeaderValue},
};
use serde_json::Value;
use tokio::{net::TcpStream, sync::mpsc, time::sleep_until};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, client_async_tls,
    tungstenite::{
        Error as WsError, Message, client::IntoClientRequest, error::ProtocolError,
        protocol::frame::coding::CloseCode,
    },
};
use url::Url;

use crate::{
    debug::ErrorContext,
    models::{Ctx, ModelError, Output},
};

pub struct Events<T>(mpsc::Sender<Result<T, ModelError>>);

impl<T> Events<T> {
    pub async fn emit(&self, event: T) -> Result<(), ModelError> {
        self.0
            .send(Ok(event))
            .await
            .map_err(|_| ModelError::Cancelled)
    }
}

async fn scoped<T>(
    ctx: &Ctx,
    task: impl Future<Output = Result<T, ModelError>>,
) -> Result<T, ModelError> {
    tokio::select! {
        biased;
        _ = ctx.cancellation_token.cancelled() => Err(ModelError::Cancelled),
        _ = sleep_until(ctx.deadline) => Err(ModelError::DeadlineExceeded),
        result = task => result,
    }
}

pub fn output<T: Send + 'static, F>(ctx: Ctx, run: impl FnOnce(Events<T>) -> F) -> Output<T>
where
    F: Future<Output = Result<(), ModelError>> + Send + 'static,
{
    let (tx, rx) = mpsc::channel(8);
    let work = run(Events(tx.clone()));
    let driver = async move {
        if let Err(error) = work.await {
            let _ = tx.send(Err(error)).await;
        }
    }
    .fuse()
    .boxed();
    stream::try_unfold((ctx, rx, driver), |(ctx, mut rx, mut driver)| async move {
        let next = scoped(&ctx, async {
            tokio::select! {
                biased;
                item = rx.recv() => item,
                () = &mut driver => rx.recv().await,
            }
            .transpose()
        })
        .await?;
        Ok(next.map(|value| (value, (ctx, rx, driver))))
    })
    .boxed()
}

pub type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub(in crate::models) async fn connect_tcp(url: &Url) -> io::Result<TcpStream> {
    let (preferred, other) = resolve_tcp(url).await?;
    connect_addresses(&preferred, &other).await
}

async fn resolve_tcp(url: &Url) -> io::Result<(Vec<SocketAddr>, Vec<SocketAddr>)> {
    let host = url
        .host_str()
        .ok_or(io::ErrorKind::InvalidInput)?
        .trim_matches(['[', ']']);
    let port = url
        .port_or_known_default()
        .ok_or(io::ErrorKind::InvalidInput)?;
    let mut addrs = tokio::net::lookup_host((host, port)).await?.peekable();
    let first = addrs
        .peek()
        .ok_or(io::ErrorKind::AddrNotAvailable)?
        .is_ipv4();
    Ok(addrs.partition(|addr| addr.is_ipv4() == first))
}

/// Don't wait for every IPv6 address to time out before trying IPv4, or vice versa.
async fn connect_addresses(
    preferred: &[SocketAddr],
    other: &[SocketAddr],
) -> io::Result<TcpStream> {
    let connect = TcpStream::connect(preferred);
    if other.is_empty() {
        return connect.await;
    }
    tokio::pin!(connect);
    tokio::select! {
        result = &mut connect => match result {
            Ok(socket) => Ok(socket),
            Err(_) => TcpStream::connect(other).await,
        },
        _ = tokio::time::sleep(Duration::from_millis(200)) => {
            let fallback = TcpStream::connect(other);
            tokio::pin!(fallback);
            futures::future::select_ok([connect, fallback]).await.map(|(socket, _)| socket)
        }
    }
}

#[derive(Clone, Debug)]
pub struct Transport {
    client: Client,
    base: Url,
    headers: HeaderMap,
}

pub fn parse_endpoint(endpoint: &str) -> Result<Url, ModelError> {
    let base =
        Url::parse(endpoint).map_err(|_| ModelError::Config("Invalid model endpoint".into()))?;
    if !matches!(base.scheme(), "http" | "https" | "ws" | "wss")
        || !base.username().is_empty()
        || base.password().is_some()
        || base.query().is_some()
        || base.fragment().is_some()
    {
        return Err(ModelError::Config(
            "Expected an HTTP or WebSocket base URL without credentials, query or fragment".into(),
        ));
    }
    Ok(base)
}

impl Transport {
    pub fn new(
        endpoint: &str,
        key: Option<&str>,
        header: &'static str,
    ) -> Result<Self, ModelError> {
        let base = parse_endpoint(endpoint)?;
        let mut headers = HeaderMap::new();
        if let Some(key) = key {
            let raw = if header == "authorization" {
                format!("Bearer {key}")
            } else {
                key.to_owned()
            };
            let mut value = HeaderValue::from_str(&raw)
                .map_err(|_| ModelError::Config("Invalid API key format".into()))?;
            value.set_sensitive(true);
            headers.insert(header, value);
        }
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| ModelError::Transport("Cannot initialize HTTP client".into()))?;
        Ok(Self {
            client,
            base,
            headers,
        })
    }

    pub fn websocket(&self) -> bool {
        matches!(self.base.scheme(), "ws" | "wss")
    }

    fn url(&self, path: &str) -> String {
        let base = self.base.as_str().trim_end_matches('/');
        if path.is_empty() || self.base.path().trim_end_matches('/').ends_with(path) {
            base.to_owned()
        } else {
            format!("{base}{path}")
        }
    }

    pub fn post(&self, path: &str) -> RequestBuilder {
        self.client
            .post(self.url(path))
            .headers(self.headers.clone())
    }

    pub async fn connect(&self, path: &str) -> Result<Socket, ModelError> {
        self.connect_with_retry(path, false).await
    }

    pub(in crate::models) async fn connect_with_retry(
        &self,
        path: &str,
        retry_once: bool,
    ) -> Result<Socket, ModelError> {
        let url = self.url(path);
        let mut retry = retry_once;
        loop {
            let mut request = url
                .as_str()
                .into_client_request()
                .map_err(|_| ModelError::Config("Invalid WebSocket endpoint".into()))?;
            request.headers_mut().extend(self.headers.clone());
            let (preferred, other) = resolve_tcp(&self.base).await.map_err(|_| {
                ModelError::Transport("DNS lookup failed for WebSocket endpoint".into())
            })?;
            let socket = connect_addresses(&preferred, &other)
                .await
                .map_err(|_| ModelError::Transport("Cannot reach WebSocket endpoint".into()))?;
            let _ = socket.set_nodelay(true);
            let error = match client_async_tls(request, socket).await {
                Ok((socket, _)) => return Ok(socket),
                Err(error) => error,
            };
            let (message, retryable) = handshake_error(error);
            if !retry || !retryable {
                return Err(ModelError::Transport(message));
            }
            retry = false;
            crate::debug::event("Retry", "WebSocket handshake · 400 ms");
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
    }
}

fn handshake_error(error: WsError) -> (String, bool) {
    if let WsError::Http(response) = error {
        let code = response.status().as_u16();
        let message = match code {
            401 | 403 => format!("WebSocket handshake rejected (HTTP {code}). Check your API key."),
            _ => format!("WebSocket handshake failed (HTTP {code})"),
        };
        return (message, code == 503);
    }
    let reset = match error {
        WsError::Io(error) => matches!(
            error.kind(),
            io::ErrorKind::ConnectionReset
                | io::ErrorKind::ConnectionAborted
                | io::ErrorKind::UnexpectedEof
        ),
        WsError::ConnectionClosed
        | WsError::Protocol(ProtocolError::ResetWithoutClosingHandshake) => true,
        _ => false,
    };
    let message = if reset {
        "WebSocket connection was reset before handshake completed"
    } else {
        "WebSocket handshake failed"
    };
    (message.into(), reset)
}

pub fn invalid_response() -> ModelError {
    ModelError::Protocol("Malformed model event".into())
}

// Treat even the provider's code and type as untrusted. Reject the entire
// field instead of truncating a credential or URL into a plausible label.
fn error_label(value: &Value) -> Option<String> {
    if let Some(code @ 400..=599) = value.as_u64() {
        return Some(code.to_string());
    }
    // Never reflect arbitrary provider strings, even short alphanumeric ones.
    let label = value.as_str()?;
    match label {
        "unsupported_endpoint"
        | "invalid_request_error"
        | "rate_limit_exceeded"
        | "model_not_found"
        | "INVALID_ARGUMENT"
        | "missing_route"
        | "route.v2"
        | "server_error"
        | "overloaded"
        | "insufficient_quota"
        | "permission_denied"
        | "UNAVAILABLE"
        | "RESOURCE_EXHAUSTED" => Some(label.into()),
        _ => None,
    }
}

pub(super) fn provider_message(prefix: &str, error: &Value) -> String {
    match error_label(&error["code"]).or_else(|| error_label(&error["type"])) {
        Some(label) => format!("{prefix} ({label})"),
        None => prefix.to_owned(),
    }
}

fn check_error(value: &Value, prefix: &str) -> Result<(), ModelError> {
    let error = if !value["error"].is_null() {
        &value["error"]
    } else if value["type"] == "error" {
        value
    } else {
        return Ok(());
    };
    Err(ModelError::Protocol(provider_message(prefix, error)))
}

async fn http_error(response: reqwest::Response, debug: Option<&ErrorContext>) -> ModelError {
    const DEBUG_LIMIT: usize = 256 * 1024;
    let code = response.status().as_u16();
    let status = format!("HTTP {code}");
    // The transcription streaming probe matches these exact strings to retry.
    let probe =
        matches!(code, 400 | 422 | 501) && response.url().path().ends_with("/audio/transcriptions");
    if probe && debug.is_none() {
        return ModelError::Transport(status);
    }
    let request_id = response
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|s| {
            s.len() <= 128
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        })
        .map(str::to_owned);
    let mut body = Vec::new();
    let mut reader = response
        .bytes_stream()
        .map_err(io::Error::other)
        .into_async_read()
        .take(if debug.is_some() {
            DEBUG_LIMIT as u64 + 1
        } else {
            4096
        });
    let complete = reader.read_to_end(&mut body).await.is_ok();
    let parsed = complete
        .then(|| serde_json::from_slice::<Value>(&body).ok())
        .flatten();
    if let Some(debug) = debug {
        let mut heading = status.clone();
        if let Some(id) = request_id {
            heading.push_str(&format!(" · Request ID {id}"));
        }
        if body.len() > DEBUG_LIMIT {
            heading.push_str(" · Response truncated at 256 KiB");
            body.truncate(DEBUG_LIMIT);
        } else if !complete {
            heading.push_str(" · Response interrupted");
        }
        debug.report(&heading, &String::from_utf8_lossy(&body), parsed.as_ref());
    }
    if !probe
        && body.len() <= 4096
        && let Some(value) = parsed
    {
        return ModelError::Transport(provider_message(&status, &value["error"]));
    }
    ModelError::Transport(status)
}

fn ws_error(_: WsError) -> ModelError {
    ModelError::Transport("WebSocket connection failed".into())
}

pub async fn send(socket: &mut Socket, value: Value) -> Result<(), ModelError> {
    crate::debug::request("WebSocket", &value);
    send_message(socket, value).await
}

pub(super) async fn send_video(
    socket: &mut Socket,
    data: String,
    observation_id: u64,
    display: Option<super::displays::Display>,
) -> Result<(), ModelError> {
    let value =
        serde_json::json!({"realtimeInput":{"video":{"mimeType":"image/jpeg","data":data}}});
    let start = std::time::Instant::now();
    socket
        .send(Message::text(value.to_string()))
        .await
        .map_err(ws_error)?;
    if let Some(d) = display {
        crate::debug::region(observation_id, d.bounds);
    } else {
        crate::debug::frame_sent(observation_id);
    }
    crate::debug::time("Video transmission", start.elapsed());
    crate::debug::screen_request("WebSocket", &value, display.map(|d| (d.number, d.total)));
    Ok(())
}

async fn send_message(socket: &mut Socket, value: Value) -> Result<(), ModelError> {
    socket
        .send(Message::text(value.to_string()))
        .await
        .map_err(ws_error)
}

pub async fn receive(socket: &mut Socket) -> Result<Option<Value>, ModelError> {
    while let Some(message) = socket.next().await {
        match message.map_err(ws_error)? {
            Message::Close(Some(frame)) if frame.code != CloseCode::Normal => {
                let code = u16::from(frame.code);
                return Err(ModelError::Transport(format!(
                    "WebSocket closed with code {code}"
                )));
            }
            Message::Close(_) => return Ok(None),
            Message::Ping(_) => socket.flush().await.map_err(ws_error)?,
            msg if msg.is_text() || msg.is_binary() => {
                let value: Value =
                    serde_json::from_slice(&msg.into_data()).map_err(|_| invalid_response())?;
                check_error(&value, "Provider rejected the request")?;
                if value
                    .pointer("/serverContent/modelTurn/parts/0/inlineData")
                    .is_none()
                {
                    crate::debug::response(&value);
                }
                crate::debug::usage(&value);
                return Ok(Some(value));
            }
            _ => {}
        }
    }
    Ok(None)
}

/// SSE data records, newline-delimited JSON or a single JSON response. The UTF-8
/// decoder sees complete lines even when a network chunk splits a code point.
pub struct Records {
    lines: stream::BoxStream<'static, io::Result<String>>,
    single: bool,
    pub done: bool,
    debug: Option<ErrorContext>,
}

impl Records {
    pub async fn send(request: RequestBuilder) -> Result<Self, ModelError> {
        let (client, request) = request.build_split();
        let request = request.map_err(|_| ModelError::Transport("HTTP request failed".into()))?;
        let debug = ErrorContext::new(request.headers());
        let response = client
            .execute(request)
            .await
            .map_err(|_| ModelError::Transport("HTTP request failed".into()))?;
        if !response.status().is_success() {
            return Err(http_error(response, debug.as_ref()).await);
        }
        let single = response
            .headers()
            .get(CONTENT_TYPE)
            .is_some_and(|v| v.as_bytes().starts_with(b"application/json"));
        let reader = response
            .bytes_stream()
            .map_err(io::Error::other)
            .into_async_read();
        let lines = futures::io::BufReader::new(reader).lines().boxed();
        Ok(Self {
            debug,
            lines,
            single,
            done: false,
        })
    }

    pub async fn next(&mut self) -> Result<Option<Value>, ModelError> {
        if self.done {
            return Ok(None);
        }
        let mut data = String::new();
        while let Some(line) = self.lines.next().await {
            let line = line.map_err(|_| ModelError::Transport("HTTP stream interrupted".into()))?;
            if self.single {
                data.push_str(&line);
                data.push('\n');
            } else if line.is_empty() {
                if !data.trim().is_empty() {
                    break;
                }
                data.clear();
            } else if let Some(field) = line.strip_prefix("data:") {
                data.push_str(field.trim_start());
                data.push('\n');
            } else if line.starts_with([':', ' '])
                || line.starts_with("event:")
                || line.starts_with("id:")
                || line.starts_with("retry:")
            {
                continue;
            } else {
                data = line;
                break;
            }
        }
        let data = data.trim();
        if data == "[DONE]" {
            self.done = true;
            return Ok(None);
        }
        if data.is_empty() {
            return Ok(None);
        }
        let value: Value = serde_json::from_str(data).map_err(|_| {
            if let Some(debug) = &self.debug {
                debug.report("Invalid response JSON", data, None);
            }
            invalid_response()
        })?;
        let checked = check_error(&value, "Provider reported an error");
        if checked.is_err()
            || matches!(
                value["type"].as_str(),
                Some("response.failed" | "response.incomplete")
            )
        {
            if let Some(debug) = &self.debug {
                debug.report("Provider stream error", data, Some(&value));
            }
        } else {
            crate::debug::response(&value);
        }
        checked?;
        Ok(Some(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_errors_never_reflect_unrecognized_codes() {
        let value = serde_json::json!({"code":"BookcaseDummy721", "type":"BookcaseDummy721"});
        assert_eq!(provider_message("Rejected", &value), "Rejected");
    }

    #[test]
    fn debug_redacts_http_and_websocket_headers() {
        for header in ["authorization", "x-goog-api-key", "x-api-key"] {
            let client = Transport::new(
                "https://example.test",
                Some("not-a-real-credential"),
                header,
            )
            .unwrap();
            assert!(!format!("{client:?}").contains("not-a-real-credential"));
        }
    }
}
