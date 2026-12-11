//! Translation via Mistral's La Plateforme API ("vibe").
//!
//! When the selected model is a `vibe:` label, translation runs against
//! `https://api.mistral.ai/v1/chat/completions` instead of the local ONNX
//! model. The API key is read from the system secret service or a 0600 file
//! under the user's config dir, falling back to `MISTRAL_API_KEY`.

use std::path::PathBuf;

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

/// `$XDG_CONFIG_HOME/pdf-translate/api-key`, else `~/.config/pdf-translate/api-key`.
/// The file is created with 0600 permissions, so only the user can read the key.
fn key_file_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| crate::store::home_dir().map(|home| home.join(".config")))
        .unwrap_or_else(|| PathBuf::from(".config"));
    base.join("pdf-translate").join("api-key")
}

fn keyring_store(key: &str) -> Result<(), String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .map_err(|e| format!("keyring unavailable: {e}"))?;
    entry
        .set_password(key)
        .map_err(|e| format!("cannot save API key to the system keyring: {e}"))
}

fn keyring_load() -> Option<String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).ok()?;
    entry.get_password().ok().filter(|key| !key.is_empty())
}

fn keyring_delete() -> Result<(), String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .map_err(|e| format!("keyring unavailable: {e}"))?;
    match entry.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("cannot delete API key: {e}")),
    }
}

/// Store the API key for future runs: in a 0600-permission file under the user's
/// config dir (readable by every process and thread of the app), mirrored
/// best-effort into the system secret service.
pub fn store_api_key(key: &str) -> Result<(), String> {
    let key = key.trim();
    let path = key_file_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    std::fs::write(&path, key).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    let _ = keyring_store(key);
    Ok(())
}

/// Load the API key saved earlier: the system keyring first, then the 0600 config file.
pub fn load_api_key() -> Option<String> {
    if let Some(key) = keyring_load() {
        return Some(key);
    }
    std::fs::read_to_string(key_file_path())
        .ok()
        .map(|raw| raw.trim().to_string())
        .filter(|key| !key.is_empty())
}

/// Remove the saved API key from both stores.
pub fn clear_api_key() -> Result<(), String> {
    let _ = keyring_delete();
    match std::fs::remove_file(key_file_path()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("cannot delete the saved API key: {e}")),
    }
}

/// The last two characters of the saved key, so the menu can show the key is recognised.
pub fn key_tail() -> Option<String> {
    let key = load_api_key()?;
    let chars: Vec<char> = key.chars().collect();
    let n = chars.len().min(2);
    Some(chars[chars.len() - n..].iter().collect())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_key_roundtrips_and_has_a_tail() {
        let _ = clear_api_key();
        assert!(load_api_key().is_none());
        store_api_key("sk-test-abcdef12").expect("store");
        assert_eq!(load_api_key().as_deref(), Some("sk-test-abcdef12"));
        assert_eq!(key_tail().as_deref(), Some("12"));
        clear_api_key().expect("clear");
        assert!(load_api_key().is_none());
    }
}
