use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use reqwest::{
    Client, StatusCode,
    header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue},
};
use serde::Deserialize;
use serde_json::json;

use super::{EDITABLE_PUNCTUATION, INSTRUCTIONS, Polisher};

const ENDPOINT: &str = "https://api.deepseek.com/chat/completions";
const MODEL: &str = "deepseek-flash";
const MAX_OUTPUT_TOKENS: u32 = 32_768;

pub struct DeepSeek {
    client: Client,
    authorization: HeaderValue,
}

#[derive(Deserialize)]
struct Completion {
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    finish_reason: String,
    message: Message,
}

#[derive(Deserialize)]
struct Message {
    content: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditedText {
    text: String,
}

impl DeepSeek {
    pub fn new(api_key: String) -> Result<Self> {
        let mut authorization = HeaderValue::from_str(&format!("Bearer {api_key}"))
            .context("LLM_API_KEY contains invalid characters")?;
        authorization.set_sensitive(true);
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(180))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .context("Cannot initialize the DeepSeek LLM HTTP client")?;
        Ok(Self {
            client,
            authorization,
        })
    }
}

impl Polisher for DeepSeek {
    async fn polish(&self, title: &str, text: &str) -> Result<String> {
        let prompt = format!("{INSTRUCTIONS}\nAllowed punctuation: {EDITABLE_PUNCTUATION}");
        let input = json!({"title": title, "text": text});
        let body = json!({
            "model": MODEL,
            "messages": [
                {"role": "system", "content": prompt},
                {"role": "user", "content": input.to_string()}
            ],
            "thinking": {"type": "disabled"},
            "response_format": {"type": "json_object"},
            "max_tokens": MAX_OUTPUT_TOKENS
        });
        let response = self
            .client
            .post(ENDPOINT)
            .header(AUTHORIZATION, self.authorization.clone())
            .header(CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .await
            .with_context(|| format!("Cannot send DeepSeek {MODEL} request"))?;
        check_status(response.status())?;
        let body = response
            .bytes()
            .await
            .with_context(|| format!("Cannot read DeepSeek {MODEL} response"))?;
        completion_text(&body).with_context(|| format!("Invalid DeepSeek {MODEL} response"))
    }
}

fn check_status(status: StatusCode) -> Result<()> {
    if status.is_success() {
        return Ok(());
    }
    let reason = match status.as_u16() {
        400 => "Invalid request format",
        401 => "Authentication failed. Check LLM_API_KEY",
        402 => "Insufficient DeepSeek account balance",
        408 | 504 => "Request timed out",
        413 => "Request body is too large",
        422 => "Invalid request parameters",
        429 => "DeepSeek rate limit reached",
        503 => "DeepSeek server overloaded",
        500..=599 => "DeepSeek server error",
        _ => "Unexpected HTTP status",
    };
    bail!(
        "DeepSeek {MODEL} returned HTTP {}. {reason}",
        status.as_u16()
    );
}

fn completion_text(body: &[u8]) -> Result<String> {
    let completion: Completion =
        serde_json::from_slice(body).map_err(|error| json_error("completion JSON", error))?;
    let choice = completion
        .choices
        .into_iter()
        .next()
        .context("The completion contains no choices")?;
    match choice.finish_reason.as_str() {
        "stop" => {}
        "length" => bail!("The edit was truncated at the {MAX_OUTPUT_TOKENS}-token output limit"),
        "content_filter" => bail!("The edit was blocked by the content filter"),
        "tool_calls" => bail!("The completion made an unexpected tool call"),
        "insufficient_system_resource" => bail!("DeepSeek ran out of inference resources"),
        "aborted" => bail!("DeepSeek interrupted generation"),
        _ => bail!("The completion returned an unrecognized finish reason"),
    }
    let content = choice
        .message
        .content
        .context("The completion has no message content")?;
    ensure!(
        !content.trim().is_empty(),
        "The completion message is empty or whitespace only"
    );
    let edit: EditedText = serde_json::from_str(&content)
        .map_err(|error| json_error("edit JSON with a text field", error))?;
    Ok(edit.text)
}

fn json_error(stage: &str, error: serde_json::Error) -> anyhow::Error {
    // Serde's full error message can include text supplied by the server or model.
    anyhow::anyhow!(
        "Cannot parse {stage} at line {}, column {} ({:?})",
        error.line(),
        error.column(),
        error.classify()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_http_failure_with_model_status_and_cause() {
        let error = check_status(StatusCode::PAYMENT_REQUIRED).unwrap_err();
        assert_eq!(
            error.to_string(),
            "DeepSeek deepseek-flash returned HTTP 402. Insufficient DeepSeek account balance"
        );
    }

    #[test]
    fn reports_completion_failures_without_echoing_content() {
        let completion = |reason, content| {
            json!({
                "choices": [{"finish_reason": reason, "message": {"content": content}}]
            })
            .to_string()
        };
        let truncated = completion("length", "unfinished edit");
        let malformed = completion("stop", "{\"unexpected payload\": 1}");
        let valid = completion("stop", "{\"text\":\"Hello.\"}");

        assert_eq!(completion_text(valid.as_bytes()).unwrap(), "Hello.");
        let error = completion_text(truncated.as_bytes())
            .unwrap_err()
            .to_string();
        assert!(error.contains("truncated"));
        assert!(!error.contains("unfinished edit"));
        let error = completion_text(malformed.as_bytes())
            .unwrap_err()
            .to_string();
        assert!(error.contains("edit JSON with a text field at line 1, column"));
        assert!(!error.contains("unexpected payload"));
    }
}
