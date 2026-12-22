//! Model discovery for the Windows picker. Never attach credentials to user URLs.
use super::{Url, secret};
use futures::{StreamExt, stream};
use reqwest::{Client, StatusCode};
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Catalog {
    Gemini,
    OpenAi,
    Transcription,
    DeepSeek,
    Ollama(String),
    Compatible(String),
}

pub fn local_url(value: &str, websocket: bool) -> Result<Url, &'static str> {
    let url = Url::parse(value).map_err(|_| "Enter a valid local server URL.")?;
    let local = match url.host() {
        Some(url::Host::Domain("localhost")) => true,
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    let protocol = if websocket {
        matches!(url.scheme(), "ws" | "wss")
    } else {
        matches!(url.scheme(), "http" | "https")
    };
    if !local
        || !protocol
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(if websocket {
            "Use a local ws:// or wss:// URL without credentials."
        } else {
            "Use a local http:// or https:// URL without credentials."
        });
    }
    Ok(url)
}

impl Catalog {
    pub fn key_name(&self) -> Option<&'static str> {
        match self {
            Self::Gemini => Some("GEMINI_API_KEY"),
            Self::DeepSeek => Some("DEEPSEEK_API_KEY"),
            Self::OpenAi | Self::Transcription => Some("OPENAI_API_KEY"),
            _ => None,
        }
    }

    fn url(&self) -> Result<Url, &'static str> {
        let address = match self {
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta/models?pageSize=1000",
            Self::OpenAi | Self::Transcription => "https://api.openai.com/v1/models",
            Self::DeepSeek => "https://api.deepseek.com/models",
            Self::Ollama(base) | Self::Compatible(base) => {
                let path = if matches!(self, Self::Ollama(_)) {
                    "/api/tags"
                } else {
                    "/models"
                };
                let mut url = local_url(base, false)?;
                url.set_path(&format!("{}{path}", url.path().trim_end_matches('/')));
                return Ok(url);
            }
        };
        Url::parse(address).map_err(|_| "Invalid provider URL.")
    }

    pub async fn fetch(&self) -> Result<Vec<String>, &'static str> {
        let mut builder = Client::builder()
            .timeout(Duration::from_secs(9))
            .redirect(reqwest::redirect::Policy::none());
        if self.key_name().is_none() {
            builder = builder.no_proxy();
        }
        let client = builder
            .build()
            .map_err(|_| "Could not start model discovery.")?;
        let mut request = client.get(self.url()?);
        if let Some(name) = self.key_name() {
            let key = secret(name).ok_or("No saved API key found.")?;
            request = if *self == Self::Gemini {
                request.header("x-goog-api-key", key.0.trim())
            } else {
                request.bearer_auth(key.0.trim())
            };
        }
        let response = request
            .send()
            .await
            .map_err(|_| "Server unavailable. Check the connection and refresh models.")?;
        match response.status() {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                return Err("The provider rejected the saved key or denied model access.");
            }
            StatusCode::TOO_MANY_REQUESTS => {
                return Err("Rate limit reached. Try refreshing later.");
            }
            code if !code.is_success() => return Err("The server did not return a model list."),
            _ => {}
        }
        let names = self.parse(Self::read_json(response).await?)?;
        if let Self::Ollama(base) = self {
            return Self::ollama_models(&client, base, names).await;
        }
        Ok(names)
    }

    async fn read_json(mut response: reqwest::Response) -> Result<Value, &'static str> {
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| "Incomplete model list.")?
        {
            if bytes.len() + chunk.len() > 4 * 1024 * 1024 {
                return Err("Model list is too large.");
            }
            bytes.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&bytes).map_err(|_| "Invalid model list.")
    }

    // /api/tags only lists installed names. Check the actual local build of each
    // model without sending prompts, screenshots or credentials.
    async fn ollama_models(
        client: &Client,
        base: &str,
        names: Vec<String>,
    ) -> Result<Vec<String>, &'static str> {
        let mut url = local_url(base, false)?;
        url.set_path(&format!("{}/api/show", url.path().trim_end_matches('/')));
        let reports = stream::iter(names)
            .map(|name| {
                let request = client
                    .post(url.clone())
                    .json(&serde_json::json!({"model":name}));
                async move {
                    let response = request.send().await.ok()?;
                    if !response.status().is_success() {
                        return None;
                    }
                    let report = Self::read_json(response).await.ok()?;
                    let caps = report["capabilities"].as_array()?;
                    let supported = ["completion", "vision", "tools"]
                        .iter()
                        .all(|required| caps.iter().any(|cap| cap == required));
                    Some((name, supported))
                }
            })
            .buffered(4);
        futures::pin_mut!(reports);
        let mut verified = Vec::new();
        let mut failed = false;
        while let Some(report) = reports.next().await {
            match report {
                Some((name, true)) => verified.push(name),
                Some((_, false)) => {}
                None => failed = true,
            }
        }
        if failed && verified.is_empty() {
            return Err(
                "Ollama could not verify model capabilities. Check the server and refresh.",
            );
        }
        Ok(verified)
    }

    fn parse(&self, body: Value) -> Result<Vec<String>, &'static str> {
        let (list, id) = match self {
            Self::Gemini | Self::Ollama(_) => ("models", "name"),
            _ => ("data", "id"),
        };
        let mut names = Vec::new();
        for item in body[list]
            .as_array()
            .ok_or("Unexpected model list format.")?
        {
            let Some(name) = item[id].as_str() else {
                continue;
            };
            let name = name.trim_start_matches("models/");
            if name.is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
                continue;
            }
            let compatible =
                match self {
                    Self::Gemini => {
                        name.contains("live")
                            || name.contains("native-audio")
                            || item["supportedGenerationMethods"].as_array().is_some_and(
                                |methods| methods.iter().any(|x| x == "bidiGenerateContent"),
                            )
                    }
                    Self::Transcription => name.contains("whisper") || name.contains("transcribe"),
                    // The Settings OpenAI route posts to Chat Completions. The
                    // modality flags alone don't identify Responses-only models.
                    Self::OpenAi if name.starts_with("gpt-5") && name.contains("-pro") => false,
                    Self::OpenAi => ![
                        "codex",
                        "deep-research",
                        "embedding",
                        "tts",
                        "transcribe",
                        "whisper",
                        "dall-e",
                        "moderation",
                        "realtime",
                        "image",
                        "sora",
                    ]
                    .iter()
                    .any(|x| name.contains(x)),
                    _ => true,
                };
            if compatible {
                names.push(name.to_owned());
            }
        }
        names.sort();
        names.dedup();
        Ok(names)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn provider_responses_are_scoped_by_role() {
        let body = json!({"data":[{"id":"gpt-4o"},{"id":"whisper-1"},{"id":"gpt-4o"}]});
        assert_eq!(Catalog::OpenAi.parse(body.clone()).unwrap(), ["gpt-4o"]);
        assert_eq!(Catalog::Transcription.parse(body).unwrap(), ["whisper-1"]);
        let chat = json!({"data":[
            {"id":"gpt-5.4-pro"},{"id":"gpt-5.2-pro-2025-12-11"},
            {"id":"gpt-5.3-codex"},{"id":"gpt-5.6-luna"},{"id":"gpt-5.4-mini"}
        ]});
        assert_eq!(
            Catalog::OpenAi.parse(chat).unwrap(),
            ["gpt-5.4-mini", "gpt-5.6-luna"]
        );
        assert_eq!(
            Catalog::DeepSeek
                .parse(json!({"data":[{"id":"deepseek-chat"}]}))
                .unwrap(),
            ["deepseek-chat"]
        );
        assert_eq!(Catalog::Gemini.parse(json!({"models":[{"name":"models/other"},{"name":"models/voice","supportedGenerationMethods":["bidiGenerateContent"]}]})).unwrap(),["voice"]);
    }

    #[tokio::test]
    async fn ollama_requires_local_vision_completion_and_tools_without_cloud_credentials() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let catalog = Catalog::Ollama(format!("http://{}", listener.local_addr().unwrap()));
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0; 2048];
            let n = socket.read(&mut buf).await.unwrap();
            let request = String::from_utf8_lossy(&buf[..n]).to_lowercase();
            assert!(request.starts_with("get /api/tags "));
            assert!(!request.contains("authorization") && !request.contains("api-key"));
            socket.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"models\":[{\"name\":\"local:model\"},{\"name\":\"text\"},{\"name\":\"vision\"},{\"name\":\"unknown\"}]}").await.unwrap();
            drop(socket);
            for _ in 0..4 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut data = Vec::new();
                let model = loop {
                    let n = socket.read(&mut buf).await.unwrap();
                    assert_ne!(n, 0);
                    data.extend_from_slice(&buf[..n]);
                    let request = String::from_utf8_lossy(&data).to_lowercase();
                    if let Some((header, body)) = request.split_once("\r\n\r\n")
                        && let Ok(value) = serde_json::from_str::<Value>(body)
                    {
                        assert!(header.starts_with("post /api/show "));
                        assert!(!header.contains("authorization") && !header.contains("api-key"));
                        break value["model"].as_str().unwrap().to_owned();
                    }
                };
                let report = match model.as_str() {
                    "local:model" => json!({"capabilities":["vision","tools","completion"]}),
                    "text" => json!({"capabilities":["completion","tools"]}),
                    "vision" => json!({"capabilities":["completion","vision"]}),
                    "unknown" => json!({}),
                    _ => panic!("unexpected model"),
                };
                let response = format!("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{report}");
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        assert_eq!(catalog.fetch().await.unwrap(), ["local:model"]);
        server.await.unwrap();
    }
}
