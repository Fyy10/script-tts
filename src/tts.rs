use std::time::Duration;

use anyhow::{Context, Result, ensure};
use reqwest::{
    Client,
    header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue},
};
use serde::Serialize;
use tokio::io::{AsyncWrite, AsyncWriteExt};
use unicode_script::{Script, UnicodeScript};

use crate::script::SpeechSegment;

const ENDPOINT: &str = "https://api.deepseek.com/v1/tools/tts";
const MAX_BILLED_CHARACTERS: usize = 10_000;
const MAX_REQUEST_BYTES: usize = 64 * 1024;

pub trait TtsProvider {
    fn validate(&self, segment: &SpeechSegment) -> Result<()>;
    async fn synthesize_wav(
        &self,
        segment: &SpeechSegment,
        output: &mut (dyn AsyncWrite + Unpin),
    ) -> Result<()>;
}

pub struct DeepSeek {
    client: Client,
    authorization: HeaderValue,
}

#[derive(Serialize)]
struct DeepSeekRequest<'a> {
    text: &'a str,
    voice_id: &'static str,
    format: &'static str,
    filter_markdown: bool,
}

impl DeepSeek {
    pub fn new(api_key: String) -> Result<Self> {
        let mut authorization = HeaderValue::from_str(&format!("Bearer {api_key}"))
            .context("TTS_API_KEY contains invalid characters")?;
        authorization.set_sensitive(true);
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(31 * 60))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .context("Cannot initialize the DeepSeek HTTP client")?;
        Ok(Self {
            client,
            authorization,
        })
    }

    fn request_body(segment: &SpeechSegment) -> Result<Vec<u8>> {
        let billed_characters: usize = segment
            .text
            .chars()
            .map(|character| 1 + usize::from(character.script() == Script::Han))
            .sum();
        ensure!(
            billed_characters <= MAX_BILLED_CHARACTERS,
            "DeepSeek allows up to {MAX_BILLED_CHARACTERS} billed characters per section (got {billed_characters})"
        );
        let body = serde_json::to_vec(&DeepSeekRequest {
            text: &segment.text,
            voice_id: "stella",
            format: "wav",
            filter_markdown: false,
        })
        .context("Cannot encode the DeepSeek request")?;
        ensure!(
            body.len() <= MAX_REQUEST_BYTES,
            "DeepSeek allows up to {MAX_REQUEST_BYTES} JSON bytes per section (got {})",
            body.len()
        );
        Ok(body)
    }
}

impl TtsProvider for DeepSeek {
    fn validate(&self, segment: &SpeechSegment) -> Result<()> {
        Self::request_body(segment).map(|_| ())
    }

    async fn synthesize_wav(
        &self,
        segment: &SpeechSegment,
        output: &mut (dyn AsyncWrite + Unpin),
    ) -> Result<()> {
        let mut response = self
            .client
            .post(ENDPOINT)
            .header(AUTHORIZATION, self.authorization.clone())
            .header(CONTENT_TYPE, "application/json")
            .body(Self::request_body(segment)?)
            .send()
            .await
            .context("DeepSeek TTS request failed")?;
        ensure!(
            response.status().is_success(),
            "DeepSeek TTS returned HTTP {}",
            response.status()
        );
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next());
        ensure!(
            content_type.is_some_and(|value| value.trim().eq_ignore_ascii_case("audio/wav")),
            "DeepSeek TTS returned an unexpected content type"
        );

        let mut header = [0; 12];
        let mut header_len = 0;
        let mut remaining = 0_u64;
        while let Some(chunk) = response
            .chunk()
            .await
            .context("Cannot read the DeepSeek WAV stream")?
        {
            let mut audio = chunk.as_ref();
            if header_len < header.len() {
                let copied = audio.len().min(header.len() - header_len);
                header[header_len..header_len + copied].copy_from_slice(&audio[..copied]);
                header_len += copied;
                if header_len < header.len() {
                    continue;
                }
                ensure!(
                    &header[..4] == b"RIFF" && &header[8..] == b"WAVE",
                    "DeepSeek TTS returned an invalid WAV header"
                );
                output
                    .write_all(&header)
                    .await
                    .context("Cannot write the WAV header")?;
                audio = &audio[copied..];
            }
            output
                .write_all(audio)
                .await
                .context("Cannot write the DeepSeek WAV stream")?;
            remaining += audio.len() as u64;
        }
        ensure!(
            remaining > 32,
            "DeepSeek TTS returned an incomplete WAV stream"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_the_deepseek_contract() {
        let segment = SpeechSegment {
            title: "Section title".to_owned(),
            text: "你好\n*literal*".to_owned(),
        };
        let body = DeepSeek::request_body(&segment).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            serde_json::json!({
                "text": "你好\n*literal*",
                "voice_id": "stella",
                "format": "wav",
                "filter_markdown": false
            })
        );
    }

    #[test]
    fn counts_han_characters_twice_against_the_request_limit() {
        let mut segment = SpeechSegment {
            title: "Section".to_owned(),
            text: "汉".repeat(5_000),
        };
        assert!(DeepSeek::request_body(&segment).is_ok());
        segment.text.push('a');
        assert!(DeepSeek::request_body(&segment).is_err());
    }
}
