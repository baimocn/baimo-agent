use anyhow::{Result, bail, ensure};
use async_openai::{
    Client,
    config::OpenAIConfig,
    types::chat::{ChatCompletionRequestUserMessageArgs, CreateChatCompletionRequestArgs},
};
use reqwest::{Url, redirect::Policy};
use std::{env, net::IpAddr, time::Duration};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Disabled,
    Loopback,
    Remote,
}

impl Mode {
    pub fn permits(self, action: &str, consent: bool) -> bool {
        match action {
            "status" => true,
            "ask" => self == Self::Loopback || (self == Self::Remote && consent),
            _ => false,
        }
    }
}

fn endpoint(raw: &str, allow_remote: bool) -> Result<(Url, Mode)> {
    let url = Url::parse(raw)?;
    ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && url.host().is_some(),
        "expected a plain model base URL"
    );
    let local = url
        .host_str()
        .and_then(|h| h.trim_matches(['[', ']']).parse::<IpAddr>().ok())
        .is_some_and(|ip| ip.is_loopback());
    match (url.scheme(), local, allow_remote) {
        ("http" | "https", true, _) => Ok((url, Mode::Loopback)),
        ("https", false, true) => Ok((url, Mode::Remote)),
        _ => bail!("use a loopback IP or explicitly allow a remote HTTPS endpoint"),
    }
}

pub struct Model {
    pub mode: Mode,
    backend: Option<(Client<OpenAIConfig>, String)>,
}

impl Model {
    pub fn load() -> Result<Self> {
        let Some(raw) = env::var_os("BAIMO_BASE_URL") else {
            return Ok(Self {
                mode: Mode::Disabled,
                backend: None,
            });
        };
        let (url, mode) = endpoint(
            &raw.into_string()
                .map_err(|_| anyhow::anyhow!("invalid URL"))?,
            env::var("BAIMO_ALLOW_REMOTE").as_deref() == Ok("1"),
        )?;
        let name = env::var("BAIMO_MODEL")?;
        ensure!(!name.trim().is_empty(), "empty model name");
        let key = env::var("BAIMO_API_KEY").unwrap_or_default();
        ensure!(key.bytes().all(|c| c.is_ascii_graphic()), "invalid API key");
        let config = OpenAIConfig::new()
            .with_api_base(url.as_str().trim_end_matches('/'))
            .with_org_id("")
            .with_project_id("")
            .with_api_key(if key.is_empty() { "unused" } else { &key });
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(40))
            .build()?;
        Ok(Self {
            mode,
            backend: Some((Client::with_config(config).with_http_client(http), name)),
        })
    }

    pub async fn ask(&self, prompt: &str) -> Result<String> {
        let (client, name) = self
            .backend
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("disabled"))?;
        let message = ChatCompletionRequestUserMessageArgs::default()
            .content(prompt)
            .build()?;
        let request = CreateChatCompletionRequestArgs::default()
            .model(name.as_str())
            .messages([message.into()])
            .build()?;
        let reply = client.chat().create(request).await?;
        reply
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| anyhow::anyhow!("missing text"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn policy_denies_unknown_and_requires_consent() {
        for m in [Mode::Disabled, Mode::Loopback, Mode::Remote] {
            assert!(!m.permits("shell", true));
            assert!(m.permits("status", false));
        }
        assert!(!Mode::Disabled.permits("ask", true));
        assert!(!Mode::Remote.permits("ask", false));
        assert!(Mode::Remote.permits("ask", true));
        assert!(Mode::Loopback.permits("ask", false));
    }

    #[test]
    fn explicit_destinations_only() {
        for url in ["http://127.0.0.1:11434/v1", "http://[::1]/v1"] {
            assert_eq!(endpoint(url, false).unwrap().1, Mode::Loopback);
        }
        for url in [
            "http://example.org",
            "https://a:b@example.org",
            "file:///tmp",
            "https://example.org/?key=x",
            "http://127.0.0.1.example.org",
        ] {
            assert!(endpoint(url, true).is_err());
        }
        assert!(endpoint("https://example.org", false).is_err());
        assert_eq!(
            endpoint("https://example.org", true).unwrap().1,
            Mode::Remote
        );
    }
}
