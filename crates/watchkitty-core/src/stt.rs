use crate::models::UserPreferences;
use std::path::Path;
use thiserror::Error;
use tracing::info;
#[cfg(target_os = "windows")]
use tracing::warn;

#[derive(Debug, Error)]
pub enum SttError {
    #[error("Audio file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Transcription HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("Transcription failed: {0}")]
    Failed(String),
    #[error(
        "No speech-to-text backend available. Configure a Whisper endpoint in Settings (e.g. local whisper.cpp http://127.0.0.1:8080/inference or OpenAI-compatible API), or install whisper-cli on PATH / set WATCHKITTY_STT_CMD."
    )]
    Unavailable,
}

/// Extract transcribed text from either JSON (`{"text": "..."}`) or plain text responses.
pub fn parse_transcription_response(body: &str) -> Result<String, SttError> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Err(SttError::Failed("Empty transcription returned".to_string()));
    }
    if let Ok(json) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if let Some(err_msg) = json
            .get("error")
            .and_then(|e| e.get("message").or(Some(e)))
            .and_then(|v| v.as_str())
        {
            return Err(SttError::Failed(err_msg.to_string()));
        }
        if let Some(t) = json.get("text").and_then(|v| v.as_str()) {
            let cleaned = t.trim().to_string();
            if cleaned.is_empty() {
                return Err(SttError::Failed("No speech detected".to_string()));
            }
            return Ok(cleaned);
        }
    }
    Ok(trimmed.to_string())
}

/// Transcribe a recorded WAV file into search query text using the best available backend:
/// 1. User-configured HTTP Whisper / OpenAI-compatible endpoint (`Settings -> Audio Transcription`)
/// 2. Local CLI (`WATCHKITTY_STT_CMD` template with `{file}`, or `whisper-cli` on `PATH`)
/// 3. Windows built-in `System.Speech` (when a desktop recognizer language pack is installed)
pub async fn transcribe_wav_file(
    wav_path: &Path,
    prefs: &UserPreferences,
    http: &reqwest::Client,
) -> Result<String, SttError> {
    let endpoint = prefs.stt_endpoint_url.trim();
    if !endpoint.is_empty() {
        info!(endpoint, "Transcribing audio via configured STT endpoint");
        return transcribe_via_http(wav_path, endpoint, prefs, http).await;
    }

    if let Ok(cmd_template) = std::env::var("WATCHKITTY_STT_CMD") {
        let tmpl = cmd_template.trim().to_string();
        if !tmpl.is_empty() {
            info!("Transcribing audio via WATCHKITTY_STT_CMD");
            return transcribe_via_command(&tmpl, wav_path).await;
        }
    }

    if let Some(res) = try_whisper_cli(wav_path, &prefs.stt_language).await {
        return res;
    }

    #[cfg(target_os = "windows")]
    {
        match try_windows_system_speech(wav_path).await {
            Ok(txt) => return Ok(txt),
            Err(e) => warn!(error = %e, "Windows System.Speech unavailable"),
        }
    }

    Err(SttError::Unavailable)
}

async fn transcribe_via_http(
    wav_path: &Path,
    endpoint: &str,
    prefs: &UserPreferences,
    http: &reqwest::Client,
) -> Result<String, SttError> {
    let bytes = tokio::fs::read(wav_path).await?;
    let file_part = reqwest::multipart::Part::bytes(bytes)
        .file_name("audio.wav")
        .mime_str("audio/wav")
        .map_err(|e| SttError::Failed(e.to_string()))?;

    let mut form = reqwest::multipart::Form::new().part("file", file_part);
    let model = prefs.stt_model.trim();
    if !model.is_empty() {
        form = form.text("model", model.to_string());
    }
    let lang = prefs.stt_language.trim();
    if !lang.is_empty() {
        form = form.text("language", lang.to_string());
    }
    form = form.text("response_format", "json".to_string());

    let mut req = http
        .post(endpoint)
        .timeout(std::time::Duration::from_secs(60))
        .multipart(form);
    let key = prefs.stt_api_key.trim();
    if !key.is_empty() {
        req = req.bearer_auth(key);
    }

    let resp = req.send().await?;
    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        return Err(SttError::Failed(format!("HTTP {status}: {}", body.trim())));
    }
    parse_transcription_response(&body)
}

async fn transcribe_via_command(template: &str, wav_path: &Path) -> Result<String, SttError> {
    let file_str = wav_path.to_string_lossy().to_string();
    let expanded = if template.contains("{file}") {
        template.replace("{file}", &file_str)
    } else {
        format!("{template} \"{file_str}\"")
    };
    let path_clone = expanded.clone();
    let output = tokio::task::spawn_blocking(move || {
        #[cfg(target_os = "windows")]
        {
            std::process::Command::new("cmd")
                .args(["/C", &path_clone])
                .output()
        }
        #[cfg(not(target_os = "windows"))]
        {
            std::process::Command::new("sh")
                .args(["-c", &path_clone])
                .output()
        }
    })
    .await
    .map_err(|e| SttError::Failed(e.to_string()))??;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(SttError::Failed(err.trim().to_string()));
    }
    let out = String::from_utf8_lossy(&output.stdout);
    parse_transcription_response(&out)
}

async fn try_whisper_cli(wav_path: &Path, lang: &str) -> Option<Result<String, SttError>> {
    let model = std::env::var("WATCHKITTY_WHISPER_MODEL").ok()?;
    if model.trim().is_empty() || !Path::new(&model).exists() {
        return None;
    }
    let wav = wav_path.to_path_buf();
    let lang_s = lang.trim().to_string();
    let out = tokio::task::spawn_blocking(move || {
        let mut cmd = std::process::Command::new("whisper-cli");
        cmd.arg("-m").arg(&model).arg("-f").arg(&wav).arg("-nt");
        if !lang_s.is_empty() {
            cmd.arg("-l").arg(&lang_s);
        }
        cmd.output()
    })
    .await;

    match out {
        Ok(Ok(o)) if o.status.success() => {
            let txt = String::from_utf8_lossy(&o.stdout);
            Some(parse_transcription_response(&txt))
        }
        Ok(Ok(o)) => Some(Err(SttError::Failed(
            String::from_utf8_lossy(&o.stderr).trim().to_string(),
        ))),
        _ => None,
    }
}

#[cfg(target_os = "windows")]
async fn try_windows_system_speech(wav_path: &Path) -> Result<String, SttError> {
    let path_str = wav_path.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$ErrorActionPreference='Stop'; \
         Add-Type -AssemblyName System.Speech; \
         $recs = [System.Speech.Recognition.SpeechRecognitionEngine]::InstalledRecognizers(); \
         if (-not $recs -or $recs.Count -eq 0) {{ throw 'no_recognizer' }}; \
         $eng = New-Object System.Speech.Recognition.SpeechRecognitionEngine($recs[0].Culture); \
         $eng.LoadGrammar((New-Object System.Speech.Recognition.DictationGrammar)); \
         $eng.SetInputToWaveFile('{path_str}'); \
         $res = $eng.Recognize([TimeSpan]::FromSeconds(25)); \
         $eng.Dispose(); \
         if ($res -and $res.Text) {{ Write-Output $res.Text }} else {{ throw 'no_speech' }}"
    );
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .output()
    })
    .await
    .map_err(|e| SttError::Failed(e.to_string()))??;

    if !output.status.success() {
        return Err(SttError::Failed(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    let out = String::from_utf8_lossy(&output.stdout);
    parse_transcription_response(&out)
}
