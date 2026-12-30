//! The ears, loaded from Hugging Face's cache here and nowhere else (load), for kalino's own process and for
//! kalino-hear; ears still loading, which a gateway answers with at once (later); and the ears served, as kalino-hear
//! serves them and kalino hear in kalino's own process (kalino hear fetches the models first, as the program fetches
//! what the voice needs), behind the gateway until the process ends, with a line on the standard output that says
//! where.

use crate::asr::{Qwen3Asr, Spoken};
use crate::endpoint::Judge;
use crate::gateway::{self, Ears, Recognizer, Take};
use crate::listen::{Listener, LocalJudge};
use crate::models::{model, Model};
use crate::onnx::joined;
use std::sync::Arc;

/// The models a gateway hears with: Silero and Smart Turn, and with `turns_only` not the recognizer.
pub fn models(turns_only: bool) -> Vec<Model> {
    let keys: &[&str] = if turns_only { &["silero", "smart_turn"] } else { &["recognizer", "silero", "smart_turn"] };
    keys.iter().map(|key| model(key)).collect()
}

/// Whether the models a gateway hears with are in the cache, as they should be: the first that is not, named.
pub fn here(turns_only: bool) -> Result<(), String> {
    models(turns_only).iter().try_for_each(|m| m.files.iter().try_for_each(|(name, ..)| m.file(name).map(|_| ())))
}

/// The ears, their models loaded from the cache: Silero and Smart Turn beside the recognizer, with `threads` CPU
/// threads for it (each of its sessions on a thread of its own too: Qwen3Asr::load), so that they take as long as
/// the recognizer's decoder alone; with `turns_only` the turns of a microphone alone, the recognizer not loaded.
pub fn load(threads: usize, turns_only: bool) -> Result<Ears, String> {
    let (listener, model) = std::thread::scope(|s| {
        let model = (!turns_only).then(|| s.spawn(|| Qwen3Asr::load(threads)));
        (Listener::load(), model.map(joined))
    });
    let listener = Arc::new(listener?);
    let recognizer: Option<Recognizer> = match model.transpose()? {
        None => None,
        Some(model) => {
            let model = Arc::new(model);
            Some(Box::new(move |context, language| {
                Ok(Arc::new(Spoken::new(model.clone(), context, language)?) as Arc<dyn Take>)
            }))
        }
    };
    let judges = Box::new(move || Box::new(LocalJudge::new(listener.clone())) as Box<dyn Judge>);
    Ok(Ears { recognizer, judges })
}

/// Ears still loading, for a gateway that answers its clients before they are there: `loaded` waits for them and gives
/// them, or why they did not load. A client's first turn waits for them, and what it sends meanwhile is kept by its
/// connection until then (gateway's microphone answers before it hears), so words said while they load are heard
/// once they are.
pub fn later(loaded: impl Fn() -> Result<Arc<Ears>, String> + Send + Sync + 'static) -> Ears {
    let loaded = Arc::new(loaded);
    let judged = loaded.clone();
    Ears {
        recognizer: Some(Box::new(move |context, language| {
            let ears = loaded()?;
            let recognizer = ears.recognizer.as_ref().ok_or("these ears hear turns alone, no words")?;
            recognizer(context, language)
        })),
        judges: Box::new(move || match judged() {
            Ok(ears) => (ears.judges)(),
            Err(why) => Box::new(Unloaded(why)),
        }),
    }
}

/// The judge of ears that did not load: every question answered with why.
struct Unloaded(String);

impl Judge for Unloaded {
    fn speech(&mut self, _window: &[u8]) -> Result<f64, String> {
        Err(self.0.clone())
    }

    fn done(&mut self, _audio: &[u8]) -> Result<f64, String> {
        Err(self.0.clone())
    }
}

/// Where a gateway is served: the host and port given, 127.0.0.1 and gateway::PORT where none is (or the port is no
/// number).
pub fn place(host: Option<&str>, port: Option<&str>) -> (String, u16) {
    (host.unwrap_or("127.0.0.1").to_string(), port.and_then(|p| p.parse().ok()).unwrap_or(gateway::PORT))
}

/// The ears loaded with `threads` CPU threads for the recognizer and served at host:port, until the process ends;
/// with `turns_only` the turns of a microphone alone, the recognizer neither checked nor loaded.
pub fn serve(host: &str, port: u16, threads: usize, turns_only: bool) -> Result<(), String> {
    here(turns_only)?;
    let ears = load(threads, turns_only)?;
    if turns_only {
        println!("The turns of a microphone, without speech recognition, on ws://{host}:{port}/ws");
    } else {
        println!("{}", serving(host, port, threads));
    }
    served(host, port, Arc::new(ears))
}

/// The line that says where speech recognition is served.
pub fn serving(host: &str, port: u16, threads: usize) -> String {
    format!("Speech recognition (Qwen3-ASR-0.6B, {threads} CPU threads) on ws://{host}:{port}/ws")
}

/// `ears` behind the gateway at host:port until the process ends; why not, when the port cannot be had.
pub fn served(host: &str, port: u16, ears: Arc<Ears>) -> Result<(), String> {
    gateway::serve(host, port, ears, None).map_err(|e| format!("{host}:{port}: {e}"))
}
