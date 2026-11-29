use std::fmt;

use crate::client::LlmClient;
use crate::types::{ChatRequest, ContentPart, LlmError, Message};

const RESPONSES_API_MIN_OUTPUT_TOKENS: u32 = 16;

pub fn probe_request(model: &str, temperature: f64) -> ChatRequest {
    ChatRequest {
        model: model.to_owned(),
        messages: vec![Message::User {
            content: vec![ContentPart::text("Reply with OK.")],
        }],
        temperature: Some(temperature),
        max_tokens: Some(RESPONSES_API_MIN_OUTPUT_TOKENS),
        ..ChatRequest::default()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProbeReport {
    pub supports_temperature: bool,
    pub supports_seed: bool,
    pub cost_usd: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProbeFailure {
    pub model: String,
    pub temperature: f64,
    pub error: LlmError,
}

impl fmt::Display for ProbeFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.error {
            LlmError::UnknownModel { .. } => {
                write!(f, "OpenRouter has no model {}", self.model)
            }
            error @ LlmError::Auth { .. } => write!(
                f,
                "{error} while probing {}; fix OPENROUTER_API_KEY or the key in the user config, since changing the model won't help",
                self.model
            ),
            error if error.is_temporary() => write!(
                f,
                "Could not probe {} at temperature {}: {error}",
                self.model, self.temperature
            ),
            error => write!(
                f,
                "{} refused a call at temperature {}: {error}",
                self.model, self.temperature
            ),
        }
    }
}

impl ProbeFailure {
    pub fn is_temporary(&self) -> bool {
        self.error.is_temporary()
    }
}

impl std::error::Error for ProbeFailure {}

pub async fn probe_model(
    client: &dyn LlmClient,
    model: &str,
    temperature: f64,
) -> Result<ProbeReport, ProbeFailure> {
    let failure = |error| ProbeFailure {
        model: model.to_owned(),
        temperature,
        error,
    };
    let model_info = client.model(model).await.map_err(failure)?;
    let probe_response = client
        .chat(&probe_request(model, temperature))
        .await
        .map_err(failure)?;
    let supports = |parameter: &str| {
        model_info
            .supported_parameters
            .iter()
            .any(|supported| supported == parameter)
    };
    Ok(ProbeReport {
        supports_temperature: supports("temperature"),
        supports_seed: supports("seed"),
        cost_usd: probe_response.usage.cost_usd,
    })
}
