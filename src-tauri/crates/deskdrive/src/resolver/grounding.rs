use super::*;
use crate::{
    desktop::{Observation, Rect},
    models::motor::{grounding, vision::Http},
};
use std::time::Duration;

impl Settings {
    pub fn validate(&self) -> Result<(), String> {
        if self.endpoint.is_empty() {
            return Ok(());
        }
        let u = url::Url::parse(&self.endpoint).map_err(|_| "Invalid grounding URL")?;
        let local = match u.host() {
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            Some(url::Host::Domain("localhost")) => true,
            _ => false,
        };
        if !u.has_host()
            || !u.username().is_empty()
            || u.password().is_some()
            || u.query().is_some()
            || u.fragment().is_some()
            || !(local && matches!(u.scheme(), "http" | "https")
                || self.allow_remote && u.scheme() == "https")
        {
            return Err("Use a loopback URL or explicitly allow a remote HTTPS endpoint without credentials.".into());
        }
        Ok(())
    }
    fn client(&self) -> Result<Http, Failure> {
        self.validate().map_err(|_| Failure::Blocked)?;
        if self.model.trim().is_empty() || self.endpoint.trim().is_empty() {
            return Err(Failure::Unavailable);
        }
        Http::new(
            &self.endpoint,
            "chat/completions",
            Some(self.model.clone()),
            None,
        )
        .map_err(|_| Failure::Unavailable)
    }
    pub async fn test(&self) -> Result<(), String> {
        let client = self
            .client()
            .map_err(|_| "Check the grounding endpoint and model.")?;
        let body = serde_json::json!({"model":self.model,"messages":[{"role":"user","content":"Reply OK"}],"max_tokens":4});
        match tokio::time::timeout(Duration::from_secs(3), client.post(body)).await {
            Ok(Ok(v)) if v.pointer("/choices/0/message").is_some() => Ok(()),
            _ => Err("Grounding connection failed or returned an incompatible reply.".into()),
        }
    }
}
pub async fn locate(
    s: &Settings,
    o: &Observation,
    d: &Description,
    roi: Rect,
) -> Result<TargetCandidate, Failure> {
    let client = s.client()?;
    let query = format!(
        "{} {} {} {} {}",
        d.role, d.label, d.description, d.relation, d.anchor
    );
    let query = if roi == o.bounds {
        query
    } else {
        serde_json::json!({"query":query,"roi":roi}).to_string()
    };
    let (point, bounds) = tokio::time::timeout(
        Duration::from_millis(2500),
        grounding::locate(&client, o, &query),
    )
    .await
    .map_err(|_| Failure::Unavailable)?
    .map_err(|_| Failure::Unavailable)?
    .ok_or(Failure::Unresolved)?;
    let (x, y) = point.to_pixel(o.bounds).map_err(|_| Failure::Blocked)?;
    let bounds = bounds.unwrap_or(Rect {
        x,
        y,
        width: 1,
        height: 1,
    });
    if !validation::contains(roi, bounds) || !bounds.contains(x, y) {
        return Err(Failure::Blocked);
    }
    Ok(TargetCandidate {
        bounds,
        physical: (x, y),
        method: "grounding",
        evidence: "model proposal",
        quality: 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn unconfigured_grounding_and_remote_consent_fail_closed() {
        let mut profile = Settings::default();
        assert!(profile.test().await.is_err());
        profile.endpoint = "https://example.invalid/v1".into();
        profile.model = "fixture".into();
        assert!(matches!(profile.client(), Err(Failure::Blocked)));
    }
}
