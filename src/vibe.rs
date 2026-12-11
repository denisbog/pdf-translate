//! Translation via Mistral's La Plateforme API ("vibe").
//!
//! When the selected model is a `vibe:` label, translation runs against
//! `https://api.mistral.ai/v1/chat/completions` instead of the local ONNX
//! model. The API key is read from `MISTRAL_API_KEY`.

use serde::Deserialize;

/// `true` when `label` selects the cloud API rather than a local ONNX model.
pub fn is_vibe(label: &str) -> bool {
    label.starts_with("vibe:")
}

/// The Mistral chat model behind a `vibe:` label.
fn chat_model(label: &str) -> &str {
    match label {
        "vibe:mistral-small" => "mistral-small-latest",
        _ => "mistral-large-latest",
    }
}

fn api_key() -> Result<String, String> {
    if let Some(key) = load_api_key() {
        return Ok(key);
    }
    std::env::var("MISTRAL_API_KEY")
        .map_err(|_| "no API key: set it in the menu or export MISTRAL_API_KEY".to_string())
}

const KEYRING_SERVICE: &str = "pdf-translate";
const KEYRING_USER: &str = "mistral_api_key";

/// Store the API key in the system secret service (Keychain / Keyring / Credential Manager).
pub fn store_api_key(key: &str) -> Result<(), String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|e| format!("keyring unavailable: {e}"))?;
    entry.set_password(key).map_err(|e| format!("cannot save API key to the system keyring: {e}"))
}

/// Load the API key from the system secret service, when one was saved there.
pub fn load_api_key() -> Option<String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).ok()?;
    entry.get_password().ok()
}

/// Remove the API key from the system secret service.
pub fn clear_api_key() -> Result<(), String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|e| format!("keyring unavailable: {e}"))?;
    match entry.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("cannot delete API key: {e}")),
    }
}

#[derive(serde::Serialize)]
struct ChatRequest {
    model: String,
    messages: Vec<ChatMessage>,
    temperature: f32,
    max_tokens: usize,
}

#[derive(serde::Serialize)]
struct ChatMessage {
    role: &'static str,
    content: String,
}

#[derive(Deserialize)]
struct ChatResponse {
    choices: Vec<Choice>,
}

#[derive(Deserialize)]
struct Choice {
    message: ResponseMessage,
}

#[derive(Deserialize)]
struct ResponseMessage {
    content: String,
}

/// Translate `sentences` into `target_name` in one batched request, keeping the
/// numbered-line format the local model uses so the same parser applies.
pub fn translate_batch(
    label: &str,
    sentences: &[String],
    target_name: &str,
) -> Result<Vec<String>, String> {
    if sentences.is_empty() {
        return Ok(Vec::new());
    }

    let numbered = sentences
        .iter()
        .enumerate()
        .map(|(index, line)| format!("{}. {}", index + 1, line))
        .collect::<Vec<_>>()
        .join("\n");

    let system = format!(
        "You are a professional translator. Translate each numbered line into {target_name}. \
         Keep the numbering: output exactly {} lines, one translation per line, and nothing else. \
         Never copy the source text, never merge or split lines. If a line is already in \
         {target_name}, copy it unchanged.",
        sentences.len(),
    );

    let body = ChatRequest {
        model: chat_model(label).to_string(),
        messages: vec![
            ChatMessage { role: "system", content: system },
            ChatMessage { role: "user", content: numbered },
        ],
        temperature: 0.2,
        max_tokens: 200 + 140 * sentences.len(),
    };

    let key = api_key()?;
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(120)))
        .user_agent("pdf-translate/0.1")
        .build()
        .new_agent();

    let response: ChatResponse = agent
        .post("https://api.mistral.ai/v1/chat/completions")
        .header("Authorization", format!("Bearer {key}"))
        .header("Content-Type", "application/json")
        .send_json(&body)
        .map_err(|err| format!("vibe request failed: {err}"))?
        .body_mut()
        .read_json()
        .map_err(|err| format!("vibe response parse failed: {err}"))?;

    let content = response
        .choices
        .into_iter()
        .next()
        .map(|choice| choice.message.content)
        .ok_or_else(|| "vibe returned no choices".to_string())?;

    crate::llm::parse_numbered(&content, sentences.len())
        .ok_or_else(|| format!("vibe did not return {} numbered lines: {}", sentences.len(), first_chars(&content, 200)))
}

fn first_chars(text: &str, count: usize) -> String {
    text.chars().take(count).collect()
}
