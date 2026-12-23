//! Optional local-LLM cleanup ("Smart" mode) for recognized transcripts.
//!
//! The model is a regular GGUF file from the post-processing catalog.  A
//! dedicated thread owns the llama.cpp backend/model so calling this never
//! blocks the UI or the ASR worker.  If the model fails, the caller keeps the
//! original transcript — Smart is a best-effort enhancement.

use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::LlamaChatMessage;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::sampling::LlamaSampler;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

const CONTEXT_TOKENS: u32 = 4096;
const MAX_NEW_TOKENS: usize = 384;
const RU_SYSTEM: &str = include_str!("../resources/smart_prompts/ru_system.txt");
const RU_REQUEST: &str = include_str!("../resources/smart_prompts/ru_request.txt");
const EN_SYSTEM: &str = include_str!("../resources/smart_prompts/en_system.txt");
const EN_REQUEST: &str = include_str!("../resources/smart_prompts/en_request.txt");

fn is_russian_transcript(transcript: &str) -> bool {
    transcript
        .chars()
        .any(|ch| matches!(ch as u32, 0x0400..=0x04FF))
}

fn prompt_parts(transcript: &str) -> (&'static str, String) {
    let (system, request) = if is_russian_transcript(transcript) {
        (RU_SYSTEM, RU_REQUEST)
    } else {
        (EN_SYSTEM, EN_REQUEST)
    };
    (system.trim(), request.replace("{transcript}", transcript))
}

enum SmartCommand {
    Run {
        token: u64,
        model_path: PathBuf,
        text: String,
        elapsed_ms: u128,
    },
    Unload,
}

pub struct SmartEvent {
    pub token: u64,
    pub original: String,
    pub elapsed_ms: u128,
    pub result: Result<String, String>,
}

/// Handle to the background Smart worker. Dropping it stops the thread after
/// its current request (the sender is disconnected).
pub struct SmartEngine {
    tx: Sender<SmartCommand>,
    pub rx: Receiver<SmartEvent>,
}

impl SmartEngine {
    pub fn spawn() -> Self {
        let (tx, rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        thread::Builder::new()
            .name("deepvoice-smart".into())
            .spawn(move || worker_loop(rx, event_tx))
            .expect("spawn Smart worker");
        Self { tx, rx: event_rx }
    }

    pub fn postprocess(&self, token: u64, model_path: PathBuf, text: String, elapsed_ms: u128) {
        let _ = self.tx.send(SmartCommand::Run {
            token,
            model_path,
            text,
            elapsed_ms,
        });
    }

    pub fn unload(&self) {
        let _ = self.tx.send(SmartCommand::Unload);
    }
}

fn worker_loop(rx: Receiver<SmartCommand>, event_tx: Sender<SmartEvent>) {
    let mut backend: Option<LlamaBackend> = None;
    let mut model: Option<LlamaModel> = None;
    let mut loaded_path: Option<PathBuf> = None;

    while let Ok(command) = rx.recv() {
        match command {
            SmartCommand::Unload => {
                model = None;
                loaded_path = None;
            }
            SmartCommand::Run {
                token,
                model_path,
                text,
                elapsed_ms,
            } => {
                if backend.is_none() {
                    match LlamaBackend::init() {
                        Ok(initialized) => backend = Some(initialized),
                        Err(error) => {
                            let _ = event_tx.send(SmartEvent {
                                token,
                                original: text,
                                elapsed_ms,
                                result: Err(format!(
                                    "llama.cpp backend init failed: {error}"
                                )),
                            });
                            continue;
                        }
                    }
                }
                let Some(backend) = backend.as_ref() else {
                    continue;
                };
                if loaded_path.as_deref() != Some(model_path.as_path()) {
                    model = None;
                    loaded_path = None;
                    match load_model(backend, &model_path) {
                        Ok(loaded) => {
                            model = Some(loaded);
                            loaded_path = Some(model_path);
                        }
                        Err(error) => {
                            let _ = event_tx.send(SmartEvent {
                                token,
                                original: text,
                                elapsed_ms,
                                result: Err(error),
                            });
                            continue;
                        }
                    }
                }
                let result = match model.as_ref() {
                    Some(model) => generate(model, backend, &text),
                    None => Err("Smart model is not loaded".into()),
                };
                let _ = event_tx.send(SmartEvent {
                    token,
                    original: text,
                    elapsed_ms,
                    result,
                });
            }
        }
    }
}

fn load_model(backend: &LlamaBackend, path: &PathBuf) -> Result<LlamaModel, String> {
    let params = LlamaModelParams::default().with_n_gpu_layers(99);
    LlamaModel::load_from_file(backend, path, &params)
        .map_err(|error| format!("load {}: {error}", path.display()))
}

fn generate(model: &LlamaModel, backend: &LlamaBackend, transcript: &str) -> Result<String, String> {
    let template = model
        .chat_template(None)
        .map_err(|error| format!("chat template: {error}"))?;
    let (system, request) = prompt_parts(transcript);
    let messages = vec![
        LlamaChatMessage::new("system".into(), system.into())
            .map_err(|error| format!("chat message: {error}"))?,
        LlamaChatMessage::new("user".into(), request)
            .map_err(|error| format!("chat message: {error}"))?,
    ];
    let prompt = model
        .apply_chat_template(&template, &messages, true)
        .map_err(|error| format!("apply chat template: {error}"))?;

    let n_ctx = NonZeroU32::new(CONTEXT_TOKENS).expect("non-zero context");
    let threads = thread::available_parallelism()
        .map(|n| i32::try_from(n.get()).unwrap_or(4).max(1).min(8))
        .unwrap_or(4);
    let ctx_params = LlamaContextParams::default()
        .with_n_ctx(Some(n_ctx))
        .with_n_threads(threads)
        .with_n_threads_batch(threads);
    let mut ctx = model
        .new_context(backend, ctx_params)
        .map_err(|error| format!("create context: {error}"))?;

    let prompt_tokens = model.vocab().tokenize(prompt.as_bytes(), true, true);
    let available = (CONTEXT_TOKENS as usize)
        .saturating_sub(prompt_tokens.len())
        .saturating_sub(1);
    let max_new = MAX_NEW_TOKENS.min(available);
    if max_new == 0 {
        return Err("transcript is too long for the Smart context".into());
    }

    let mut batch = LlamaBatch::new(CONTEXT_TOKENS as usize, 1);
    let last = prompt_tokens.len() - 1;
    for (index, token) in prompt_tokens.iter().enumerate() {
        batch
            .add(*token, index as i32, &[0], index == last)
            .map_err(|error| format!("prompt batch: {error}"))?;
    }
    ctx.decode(&mut batch)
        .map_err(|error| format!("prompt decode: {error}"))?;

    let mut sampler = LlamaSampler::chain_simple([
        LlamaSampler::top_k(20),
        LlamaSampler::top_p(0.8, 1),
        LlamaSampler::temp(0.2),
        LlamaSampler::dist(42),
    ]);
    let mut generated = Vec::new();
    let mut n_cur = prompt_tokens.len() as i32;
    for _ in 0..max_new {
        let token = sampler.sample(&ctx, batch.n_tokens() - 1);
        sampler.accept(token);
        if model.vocab().is_eog(token) {
            break;
        }
        generated.push(token);
        batch.clear();
        batch
            .add(token, n_cur, &[0], true)
            .map_err(|error| format!("token batch: {error}"))?;
        ctx.decode(&mut batch)
            .map_err(|error| format!("token decode: {error}"))?;
        n_cur += 1;
    }

    let bytes = model.vocab().detokenize(&generated, true, true);
    let text = String::from_utf8_lossy(&bytes).trim().to_string();
    Ok(clean_output(&text))
}

fn clean_output(text: &str) -> String {
    let trimmed = text.trim();
    let unwrapped = trimmed
        .strip_prefix("```text\n")
        .and_then(|s| s.strip_suffix("\n```"))
        .or_else(|| trimmed.strip_prefix("```\n").and_then(|s| s.strip_suffix("\n```")))
        .unwrap_or(trimmed)
        .trim();
    unwrapped.to_string()
}

#[cfg(test)]
mod tests {
    use super::{clean_output, is_russian_transcript};

    #[test]
    fn strips_code_fence_wrapper() {
        assert_eq!(clean_output("```text\nHello.\n```"), "Hello.");
        assert_eq!(clean_output("  Hello.  "), "Hello.");
    }

    #[test]
    fn selects_prompt_language_from_transcript() {
        assert!(is_russian_transcript("привет, это тест"));
        assert!(!is_russian_transcript("hello, this is a test"));
        assert!(is_russian_transcript("deploy Docker Compose, пожалуйста"));
    }
}
