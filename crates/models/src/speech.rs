//! Speech recognition by an API over a WebSocket: Soniox's real-time API, Volcengine's streaming speech recognition
//! 2.0 (Doubao), OpenAI's realtime transcription, Gemini's Live API for transcription, and a server of the user's own
//! that speaks QVoice's protocol (a QVoice gateway, or `kalino hear` on another computer). Each is a recognizer for the gateway (kalino_voice::gateway), behind the Take the recognizer
//! on this machine is behind too, so the microphone, the echo canceller and the turns stay as they are: only the
//! words come from elsewhere.
//!
//! One WebSocket per utterance, on a thread of its own, opened when the utterance's first audio comes: one nobody
//! speaks in opens none, and nothing is sent while nobody speaks. It goes through the user's proxy with the system's
//! certificates, as every request does (api::websocket). Audio added while it opens waits, and goes once it is open.
//! A partial is the words the API sent last, at once. The final asks the API to finish what it has heard (Soniox: its
//! finalize message; Volcengine: the last packet, for it has no finalize and the last packet ends its stream; OpenAI:
//! a commit; Gemini: the end of the speaker's activity; a server of the user's own: its finish message, after which
//! it closes the stream) and waits for the answer (Waits:
//! `last` seconds at most once it is asked). The user may speak on after a final (the gateway's lull): Soniox goes on
//! on the same stream; the others on a new one, opened when the final is cancelled (the gateway's sign that the user
//! spoke on) or another final is asked for, its words after the ones before.
//!
//! The protocols as their documentation has them: Soniox docs.soniox.com/api-reference/stt/websocket-api and
//! /stt/rt/manual-finalization; Volcengine docs.volcengine.com/docs/6561/1354869, whose binary frames are written
//! and read as its Python demo does (frame, parse); OpenAI platform.openai.com/docs/guides/realtime-transcription;
//! Gemini ai.google.dev/gemini-api/docs/live-api; a server of the user's own as crates/voice gateway.rs serves one
//! utterance.

use std::io::{self, Read, Write};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use kalino_voice::asr::Failed;
use kalino_voice::gateway::{Recognizer, Take};
use kalino_voice::mel::SR;
use kalino_voice::words::hotwords;
use serde_json::{json, Value};
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::{Message, WebSocket};

use crate::api::{self, lock, Conn, Header};
use kalino_base::lang::tr;

/// A speech recognition API: its kind (the name settings give it), its title as shown, the address of its WebSocket,
/// the environment variable that gives its key, whether it takes an app id besides the key, and whether the user gives
/// its address (a server of their own, which takes no key), whether the user is offered it, and what a minute of audio
/// sent to it costs in US dollars (None where Kalino knows no price: counted at the dearest, audio_cost).
pub struct SpeechApi {
    pub kind: &'static str,
    pub title: &'static str,
    pub url: &'static str,
    pub env: &'static str,
    pub app_id: bool,
    pub address: bool,
    pub offered: bool,
    pub per_minute: Option<f64>,
}

/// The speech APIs. Volcengine's key is an access token from its older console, which goes with the app id, or an
/// API key from its newer console, which goes alone (the app id left empty). A server of the user's own speaks
/// QVoice's protocol, as `kalino hear` (crates/voice gateway.rs) and a QVoice gateway do.
pub const APIS: [SpeechApi; 5] = [
    SpeechApi { kind: "soniox", title: "Soniox", url: "wss://stt-rt.soniox.com/transcribe-websocket",
                env: "SONIOX_API_KEY", app_id: false, address: false, offered: false, per_minute: None },
    SpeechApi { kind: "volcengine", title: "Volcengine", url: "wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async",
                env: "VOLCENGINE_ACCESS_TOKEN", app_id: true, address: false, offered: true,
                per_minute: Some(1.0 / 60.0 / 7.1) },   // 1 yuan an hour (its price page, 2026-12-30), 7.1 yuan a dollar
    SpeechApi { kind: "openai_speech", title: "OpenAI", url: "wss://api.openai.com/v1/realtime?intent=transcription",
                env: "OPENAI_API_KEY", app_id: false, address: false, offered: true,
                per_minute: Some(0.017) },              // gpt-live-transcribe (its price page, 2026-12-30)
    SpeechApi { kind: "gemini_speech", title: "Gemini",
                url: "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent",
                env: "GEMINI_API_KEY", app_id: false, address: false, offered: true,
                per_minute: Some(0.0064) },             // $0.0038 of audio and $0.0026 of text a minute (2026-12-30)
    SpeechApi { kind: "speech_server", title: "Your own server", url: "", env: "", app_id: false, address: true,
                offered: true, per_minute: Some(0.0) },
];

/// The speech API of this kind.
pub fn speech_api(kind: &str) -> Option<&'static SpeechApi> {
    APIS.iter().find(|a| a.kind == kind)
}

/// How long an utterance waits on its API, in seconds: for the connection to open, and for the final once asked for.
#[derive(Clone, Copy, Debug)]
pub struct Waits {
    pub open: f64,
    pub last: f64,
}

pub const WAITS: Waits = Waits { open: 10.0, last: 5.0 };

const POLL: Duration = Duration::from_millis(10);   // how often an idle connection looks for what the API sent
const MOST: usize = 200;                            // characters of what an API said that a message repeats at most
pub const SONIOX_MODEL: &str = "stt-rt-v6";
pub const OPENAI_MODEL: &str = "gpt-live-transcribe";
pub const GEMINI_MODEL: &str = "models/gemini-transcribe-live-1";
/// The sample rate OpenAI takes PCM at.
pub const OPENAI_RATE: usize = 24000;
pub const PIECE: usize = SR / 5 * 2;                // bytes of audio a binary message holds at most (0.2 s)
/// The Volcengine resource asked for: streaming recognition 2.0 billed by the hour of audio (volc.seedasr.sauc.concurrent
/// is the one billed by concurrent streams; 1.0's are volc.bigasr.sauc.duration and .concurrent).
pub const VOLCENGINE_RESOURCE: &str = "volc.seedasr.sauc.duration";
/// Bytes of audio in a Volcengine packet: 0.1 s, its documentation asking for 100 to 200 ms.
pub const PACKET: usize = SR / 10 * 2;

/// The language codes of the names the gateway passes (Qwen3-ASR's), as language hints.
const LANGUAGES: [(&str, &str); 18] = [
    ("Chinese", "zh"), ("English", "en"), ("Cantonese", "zh"), ("Japanese", "ja"), ("Korean", "ko"), ("French", "fr"),
    ("German", "de"), ("Spanish", "es"), ("Italian", "it"), ("Portuguese", "pt"), ("Russian", "ru"), ("Arabic", "ar"),
    ("Dutch", "nl"), ("Turkish", "tr"), ("Vietnamese", "vi"), ("Thai", "th"), ("Indonesian", "id"), ("Hindi", "hi"),
];

/// What `seconds` of audio sent to the speech API `kind` cost, in US dollars: at its price, or at the dearest one's
/// where it has none.
pub fn audio_cost(kind: &str, seconds: f64) -> f64 {
    let dearest = APIS.iter().filter_map(|a| a.per_minute).fold(0.0, f64::max);
    let per_minute = speech_api(kind).map_or(dearest, |a| a.per_minute.unwrap_or(dearest));
    per_minute * seconds / 60.0
}

/// Whether a recognizer takes the key it was made with: half a second of silence recognized; why not where it was
/// not, as a recognition that fails says it.
pub fn tried(recognizer: &Recognizer) -> Result<(), String> {
    let take = recognizer("", "")?;
    take.add(&vec![0u8; SR]);                     // 16-bit samples: SR bytes are half a second
    match take.decode(1, true) {
        Ok(_) => Ok(()),
        Err(Failed::Error(why)) => Err(why),
        Err(Failed::Cancelled) => Err("cancelled".into()),
    }
}

/// The recognizer of this kind, with this key (and app id, where the API takes one). A server of the user's own is
/// asked for at its address (recognizer_at).
pub fn recognizer(kind: &str, key: &str, app_id: &str) -> Result<Recognizer, String> {
    let api = speech_api(kind).ok_or_else(|| format!("no speech API is called {kind:?}"))?;
    recognizer_at(kind, api.url, key, app_id, WAITS)
}

/// The recognizer of this kind at an address (a server of the user's own, a stand-in, a region of the API's own),
/// waiting so long. A server of the user's own takes no key, and its address is a ws:// or wss:// one.
pub fn recognizer_at(kind: &str, url: &str, key: &str, app_id: &str, waits: Waits) -> Result<Recognizer, String> {
    let api = speech_api(kind).ok_or_else(|| format!("no speech API is called {kind:?}"))?;
    let (url, key, app_id) = (url.trim().to_string(), key.trim().to_string(), app_id.trim().to_string());
    let title = || tr(api.title, &[]);
    if api.address && url.is_empty() {
        return Err(tr("{api} needs an address.", &[("api", &title())]));
    }
    if let Some(why) = address_wrong(api.title, &url) {
        return Err(why);
    }
    if !api.address && key.is_empty() {
        return Err(tr("{api} needs an API key.", &[("api", &title())]));
    }
    Ok(Box::new(move |context: &str, language: &str| {
        let named = Named { title: api.title, key: key_words(api, &app_id),
                            at: api.address.then(|| api::split(&url).shown()) };
        let wire: Box<dyn Wire> = match api.kind {
            "soniox" => Box::new(Soniox::new(named.clone(), &key, context, language)),
            "volcengine" => Box::new(Volcengine::new(named.clone(), &key, &app_id, context)),
            "openai_speech" => Box::new(OpenAi::new(named.clone(), &key, context, language)),
            "gemini_speech" => Box::new(Gemini::new(named.clone(), &key, context)),
            _ => Box::new(Server::new(named.clone(), context, language)),
        };
        let secrets = [key.clone(), app_id.clone()].into_iter().filter(|s| !s.is_empty()).collect();
        Ok(Arc::new(Cloud::start(named, &url, wire, secrets, waits)) as Arc<dyn Take>)
    }))
}

/// What is wrong with a speech API's address, in words (of the API titled so); None where nothing is: a ws:// or wss://
/// address with a host.
pub fn address_wrong(title: &str, url: &str) -> Option<String> {
    let at = api::split(url.trim());
    (!["ws", "wss"].contains(&at.scheme.as_str()) || at.netloc.is_empty())
        .then(|| tr("{api} needs an address that starts with ws:// or wss://.", &[("api", &tr(title, &[]))]))
}

/// What the user is told the key is; none for a server that takes none.
fn key_words(api: &SpeechApi, app_id: &str) -> &'static str {
    if api.address { "" } else if api.app_id && !app_id.is_empty() { "access token or App ID" } else { "API key" }
}

/// The language hints for a language the gateway names (or its code): its code, and English beside it, for the names
/// of apps and files are often English. None for a language not known here.
pub fn hints(language: &str) -> Vec<String> {
    let language = language.trim();
    let code = LANGUAGES.iter().find(|(name, _)| name.eq_ignore_ascii_case(language)).map(|(_, c)| c.to_string())
        .or_else(|| (language.len() == 2 && language.chars().all(|c| c.is_ascii_lowercase())).then(|| language.into()));
    match code {
        None => Vec::new(),
        Some(c) if c == "en" => vec![c],
        Some(c) => vec![c, "en".into()],
    }
}

// -------------------------------------------------------------------------------------------- what the user is told

/// An API's title, what its key is called ("" for none) and, for a server of the user's own, its address: what the
/// user is told calls the API by its title, and such a server by its address.
#[derive(Clone)]
struct Named {
    title: &'static str,
    key: &'static str,
    at: Option<String>,
}

/// What an API's own words come to in a message: on one line, cut short.
fn quoted(said: &str) -> String {
    let line = said.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > MOST { line.chars().take(MOST).collect::<String>() + "..." } else { line }
}

impl Named {
    /// What the user is told the API is: its title, or a server of the user's own by its address.
    fn name(&self) -> String {
        self.at.clone().unwrap_or_else(|| tr(self.title, &[]))
    }

    /// The API turned the stream down, with an HTTP status (Soniox's error_code is one).
    fn refused(&self, status: u64, said: &str) -> String {
        let (t, code, words) = (self.name(), status.to_string(), tr(self.key, &[]));
        let (api, key) = (("api", t.as_str()), ("key", words.as_str()));
        match status {
            401 | 403 if self.key.is_empty() => tr("{api} refused the stream ({code}).", &[api, ("code", &code)]),
            401 => tr(if self.key == "API key" { "{api} rejected the API key." } else { "{api} rejected the access token or App ID." },
                      &[api]),
            403 => tr("{api} denied access. Check that streaming speech recognition is enabled for this {key}.",
                      &[api, key]),
            402 => tr("{api}: the account has no remaining balance.", &[api]),
            408 => tr("{api} timed out waiting for audio.", &[api]),
            429 => tr("{api} is at its stream limit. Try again later.", &[api]),
            500..=599 => tr("{api} service error ({code}). Try again later.", &[api, ("code", &code)]),
            _ if said.is_empty() => tr("{api} refused the stream ({code}).", &[api, ("code", &code)]),
            _ => tr("{api} refused the stream ({code}): {said}", &[api, ("code", &code), ("said", &quoted(said))]),
        }
    }

    /// The connection could not be had, or broke.
    fn lost(&self, e: &api::Error) -> String {
        let t = self.name();
        match e {
            api::Error::Api(a) => self.refused(a.status as u64, if a.message.is_empty() { &a.text } else { &a.message }),
            api::Error::Unreached(s) if s.contains("through the proxy") => {
                tr("Cannot reach {api} through the proxy. Check the proxy and network settings.", &[("api", &t)])
            }
            api::Error::Unreached(_) if self.at.is_some() => {
                tr("Cannot reach {api}. Check that the server is running.", &[("api", &t)])
            }
            api::Error::Unreached(_) => tr("Cannot reach {api}. Check the network connection.", &[("api", &t)]),
            api::Error::Timeout(_) => self.late(),
            api::Error::Cut(_) | api::Error::Dropped(_) => self.closed(),
            api::Error::Broken(s) | api::Error::Address(s) => format!("{t}: {s}"),
        }
    }

    fn late(&self) -> String {
        tr("{api} did not respond in time. Check the network connection.", &[("api", &self.name())])
    }

    fn closed(&self) -> String {
        tr("The connection to {api} was closed. Check the network connection.", &[("api", &self.name())])
    }

    fn odd(&self) -> String {
        tr("{api} returned an unexpected response.", &[("api", &self.name())])
    }

    /// The API's own words on what went wrong.
    fn said(&self, said: &str) -> String {
        tr("{api} reported an error: {said}", &[("api", &self.name()), ("said", &quoted(said))])
    }
}

// ------------------------------------------------------------------------------------------------------- the wires

/// What a message from the API says.
#[derive(Debug, PartialEq)]
enum Heard {
    Nothing,
    Words(String),              // the words so far, all of them
    Final(String),              // the words heard out
}

/// One API's side of an utterance: what goes out on a stream and what is read of what comes back. A stream is one
/// WebSocket, and an utterance has one, or more where a final ends it (ends).
trait Wire: Send {
    /// The headers of a new stream's handshake.
    fn headers(&self) -> Vec<Header>;
    /// The first message on a new stream.
    fn opening(&mut self) -> Message;
    /// What of `pcm` is ready to go, taken out of it.
    fn audio(&mut self, pcm: &mut Vec<u8>) -> Vec<Message>;
    /// All of `pcm`, and the API asked for the final of what it heard.
    fn finish(&mut self, pcm: &mut Vec<u8>) -> Vec<Message>;
    /// Whether a final ends the stream.
    fn ends(&self) -> bool;
    /// What a message the API sent says; what the user is told when it is an error.
    fn read(&mut self, m: Message) -> Result<Heard, String>;
    /// The message that gives up a stream let go before its final, where the API has one.
    fn leaving(&self) -> Option<Message> {
        None
    }
}

/// Soniox: the key in the Authorization header, a start request (JSON) with the settings, the audio as binary
/// messages, {"type": "finalize"} for the final: every word so far comes back final, then a <fin> token. Each answer
/// carries the words made final since the one before, and the words not final yet, all of them.
struct Soniox {
    named: Named,
    key: String,
    config: Value,
    finals: String,
    pending: String,
}

impl Soniox {
    fn new(named: Named, key: &str, context: &str, language: &str) -> Soniox {
        Soniox { named, key: key.into(), config: soniox_config(context, language), finals: String::new(),
                 pending: String::new() }
    }
}

/// Soniox's start request: the model, the audio's format, the language hints, and the context: the hotwords it names
/// as terms, or a context of other words as text.
fn soniox_config(context: &str, language: &str) -> Value {
    let mut c = json!({"model": SONIOX_MODEL, "audio_format": "pcm_s16le", "sample_rate": SR, "num_channels": 1});
    let hints = hints(language);
    if !hints.is_empty() {
        c["language_hints"] = json!(hints);
    }
    let words = hotwords(context);
    if !words.is_empty() {
        c["context"] = json!({"terms": words});
    } else if !context.trim().is_empty() {
        c["context"] = json!({"text": context});
    }
    c
}

impl Wire for Soniox {
    fn headers(&self) -> Vec<Header> {
        vec![("Authorization".into(), format!("Bearer {}", self.key)), ("User-Agent".into(), api::USER_AGENT.into())]
    }

    fn opening(&mut self) -> Message {
        Message::text(self.config.to_string())
    }

    fn audio(&mut self, pcm: &mut Vec<u8>) -> Vec<Message> {
        let all = std::mem::take(pcm);
        all.chunks(PIECE).map(|c| Message::binary(c.to_vec())).collect()
    }

    fn finish(&mut self, pcm: &mut Vec<u8>) -> Vec<Message> {
        let mut out = self.audio(pcm);
        out.push(Message::text(json!({"type": "finalize"}).to_string()));
        out
    }

    fn ends(&self) -> bool {
        false
    }

    fn read(&mut self, m: Message) -> Result<Heard, String> {
        let Message::Text(text) = m else { return Ok(Heard::Nothing) };
        let v: Value = serde_json::from_str(text.as_str()).map_err(|_| self.named.odd())?;
        let code = v.get("error_code").filter(|c| !c.is_null());
        if code.is_some() || v.get("error_type").is_some_and(|t| !t.is_null()) {
            let status = code.and_then(|c| c.as_u64().or_else(|| c.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0);
            return Err(self.named.refused(status, v["error_message"].as_str().unwrap_or("")));
        }
        let (mut fin, mut pending) = (None, String::new());
        for token in v["tokens"].as_array().into_iter().flatten() {
            let t = token["text"].as_str().unwrap_or("");
            if t == "<fin>" {
                fin = Some(self.finals.trim().to_string());
            } else if t.starts_with('<') && t.ends_with('>') {
                continue;                       // another mark of its own (<end>), no word
            } else if token["is_final"] == true {
                self.finals.push_str(t);
            } else {
                pending.push_str(t);
            }
        }
        self.pending = pending;
        if let Some(words) = fin {
            return Ok(Heard::Final(words));
        }
        if v["finished"] == true {
            return Err(self.named.closed());
        }
        Ok(Heard::Words(format!("{}{}", self.finals, self.pending).trim().to_string()))
    }
}

/// Volcengine: the key as headers (the access token with the app id, or the newer console's API key alone), and binary
/// frames: a full request with the settings, then the audio in numbered packets, the last flagged with its number
/// negated. Its answer to the last packet is flagged last too and holds the final; the stream ends there. Each answer
/// holds the stream's words so far, all of them.
struct Volcengine {
    named: Named,
    key: String,
    app_id: String,
    config: Value,
    seq: i32,
    carried: String,            // the words of the streams before this one
    stream: String,             // this stream's
}

impl Volcengine {
    fn new(named: Named, key: &str, app_id: &str, context: &str) -> Volcengine {
        Volcengine { named, key: key.into(), app_id: app_id.into(), config: volcengine_config(context), seq: 1,
                     carried: String::new(), stream: String::new() }
    }
}

/// Volcengine's full request: the audio's format, and the hotwords the context names (or a context of other words as
/// the conversation so far). Its streaming API takes no language.
fn volcengine_config(context: &str) -> Value {
    let mut request = json!({"model_name": "bigmodel", "enable_itn": true, "enable_punc": true, "enable_ddc": false,
                             "show_utterances": true, "result_type": "full"});
    let words = hotwords(context);
    let corpus = if !words.is_empty() {
        Some(json!({"hotwords": words.iter().map(|w| json!({"word": w})).collect::<Vec<_>>()}))
    } else if !context.trim().is_empty() {
        Some(json!({"context_type": "dialog_ctx", "context_data": [{"text": context}]}))
    } else {
        None
    };
    if let Some(c) = corpus {
        request["corpus"] = json!({"context": c.to_string()});
    }
    json!({"user": {"uid": "kalino"}, "audio": {"format": "pcm", "codec": "raw", "rate": SR, "bits": 16, "channel": 1},
           "request": request})
}

/// Two streams' words one after the other: a space between them where both sides are Latin script.
fn joined(before: &str, after: &str) -> String {
    let (before, after) = (before.trim(), after.trim());
    let spaced = before.chars().last().is_some_and(|c| c.is_ascii_graphic())
        && after.chars().next().is_some_and(|c| c.is_ascii_alphanumeric());
    match (before.is_empty(), after.is_empty()) {
        (true, _) => after.to_string(),
        (_, true) => before.to_string(),
        _ if spaced => format!("{before} {after}"),
        _ => format!("{before}{after}"),
    }
}

impl Wire for Volcengine {
    fn headers(&self) -> Vec<Header> {
        let id = api::uuid();
        let mut h: Vec<Header> = if self.app_id.is_empty() {
            vec![("X-Api-Key".into(), self.key.clone())]
        } else {
            vec![("X-Api-App-Key".into(), self.app_id.clone()), ("X-Api-Access-Key".into(), self.key.clone())]
        };
        h.extend([("X-Api-Resource-Id".into(), VOLCENGINE_RESOURCE.into()), ("X-Api-Connect-Id".into(), id.clone()),
                  ("X-Api-Request-Id".into(), id), ("X-Api-Sequence".into(), "-1".into()),
                  ("User-Agent".into(), api::USER_AGENT.into())]);
        h
    }

    fn opening(&mut self) -> Message {
        self.seq = 1;
        self.stream.clear();
        Message::binary(request_frame(self.seq, &self.config))
    }

    /// Whole packets, the audio after the last of them kept back: the last packet must have some.
    fn audio(&mut self, pcm: &mut Vec<u8>) -> Vec<Message> {
        let mut out = Vec::new();
        while pcm.len() > PACKET {
            self.seq += 1;
            let piece: Vec<u8> = pcm.drain(..PACKET).collect();
            out.push(Message::binary(audio_frame(self.seq, &piece, false)));
        }
        out
    }

    fn finish(&mut self, pcm: &mut Vec<u8>) -> Vec<Message> {
        let mut out = self.audio(pcm);
        self.seq += 1;
        out.push(Message::binary(audio_frame(self.seq, &std::mem::take(pcm), true)));
        out
    }

    fn ends(&self) -> bool {
        true
    }

    fn read(&mut self, m: Message) -> Result<Heard, String> {
        let data = match m {
            Message::Binary(data) => data,
            Message::Text(_) => return Err(self.named.odd()),
            _ => return Ok(Heard::Nothing),
        };
        let f = parse(&data).map_err(|_| self.named.odd())?;
        if f.kind == SERVER_ERROR {
            let said = String::from_utf8_lossy(&f.payload).into_owned();
            return Err(volcengine_error(&self.named, f.code.unwrap_or(0), &said));
        }
        if f.kind != SERVER_FULL {
            return Ok(Heard::Nothing);
        }
        let payload: Value = serde_json::from_slice(&f.payload).unwrap_or(Value::Null);
        let result = match &payload["result"] {
            Value::Array(all) => all.first().cloned().unwrap_or(Value::Null),
            other => other.clone(),
        };
        if let Some(text) = result["text"].as_str() {
            self.stream = text.to_string();
        }
        let words = joined(&self.carried, &self.stream);
        if f.last {
            self.carried.clone_from(&words);
            self.stream.clear();
            return Ok(Heard::Final(words));
        }
        Ok(Heard::Words(words))
    }
}

/// What the user is told of an error frame, by its code (the documentation's table).
fn volcengine_error(named: &Named, code: u32, said: &str) -> String {
    let (t, number) = (named.name(), code.to_string());
    let (api, code_is) = (("api", t.as_str()), ("code", number.as_str()));
    match code {
        45000002 => tr("{api} received no audio.", &[api]),
        45000081 => tr("{api} timed out waiting for audio.", &[api]),
        45000151 => tr("{api} does not accept the audio format.", &[api]),
        55000031 => tr("{api} is busy. Try again later.", &[api]),
        55000000..=55099999 => tr("{api} service error ({code}). Try again later.", &[api, code_is]),
        _ if said.is_empty() => tr("{api} refused the stream ({code}).", &[api, code_is]),
        _ => tr("{api} refused the stream ({code}): {said}", &[api, code_is, ("said", &quoted(said))]),
    }
}

// ----------------------------------------------------------------------------------------- Volcengine's frames

// A frame: a 4-byte header, then by its kind a sequence number (int32, where the flags say so), a payload's size
// (uint32) and the payload; an error has an error code (uint32) and the message's size before the message. Integers
// are big-endian. The header's bytes: the protocol's version (1) and the header's size in 4-byte words (1); the kind
// and its flags; the serialization and the compression; one reserved. Every payload is gzipped, audio's marked JSON
// too, as the demo sends them.
pub const CLIENT_FULL: u8 = 0b0001;
pub const CLIENT_AUDIO: u8 = 0b0010;
pub const SERVER_FULL: u8 = 0b1001;
pub const SERVER_ERROR: u8 = 0b1111;
const POSITIVE: u8 = 0b0001;                // a sequence number follows
const LAST_NEGATIVE: u8 = 0b0011;           // the last, its sequence number negated
const JSON: u8 = 0b0001;
const GZIP: u8 = 0b0001;
const UNZIPPED_MOST: u64 = 16 << 20;        // bytes a payload may unpack to

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut z = GzEncoder::new(Vec::new(), Compression::fast());
    let _ = z.write_all(data);
    z.finish().unwrap_or_default()
}

fn gunzip(data: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    GzDecoder::new(data).take(UNZIPPED_MOST).read_to_end(&mut out)?;
    Ok(out)
}

fn frame(kind: u8, flags: u8, seq: i32, body: &[u8]) -> Vec<u8> {
    let z = gzip(body);
    let mut out = vec![0x11, (kind << 4) | flags, (JSON << 4) | GZIP, 0];
    out.extend(seq.to_be_bytes());
    out.extend((z.len() as u32).to_be_bytes());
    out.extend(z);
    out
}

/// The full client request that opens a stream: its settings.
pub fn request_frame(seq: i32, config: &Value) -> Vec<u8> {
    frame(CLIENT_FULL, POSITIVE, seq, config.to_string().as_bytes())
}

/// A packet of audio; the last carries the last flag and its sequence number negated.
pub fn audio_frame(seq: i32, pcm: &[u8], last: bool) -> Vec<u8> {
    if last { frame(CLIENT_AUDIO, LAST_NEGATIVE, -seq, pcm) } else { frame(CLIENT_AUDIO, POSITIVE, seq, pcm) }
}

/// A frame read, from either side: its payload unpacked (an error's message as it came).
#[derive(Debug)]
pub struct Frame {
    pub kind: u8,
    pub flags: u8,
    pub seq: Option<i32>,
    pub last: bool,
    pub code: Option<u32>,
    pub payload: Vec<u8>,
}

/// The next `n` bytes of a frame, taken off its rest.
fn cut<'a>(rest: &mut &'a [u8], n: usize) -> Result<&'a [u8], String> {
    if rest.len() < n {
        return Err("a frame cut short".into());
    }
    let (head, tail) = rest.split_at(n);
    *rest = tail;
    Ok(head)
}

/// The next big-endian uint32 of a frame.
fn word(rest: &mut &[u8]) -> Result<u32, String> {
    cut(rest, 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

pub fn parse(data: &[u8]) -> Result<Frame, String> {
    if data.len() < 4 || data[0] >> 4 != 1 {
        return Err("not a version 1 frame".into());
    }
    let size = (data[0] & 0x0f) as usize * 4;
    let (kind, flags, comp) = (data[1] >> 4, data[1] & 0x0f, data[2] & 0x0f);
    let rest = &mut data.get(size..).ok_or("a header cut short")?;
    if kind == SERVER_ERROR {
        let code = word(rest)?;
        let n = word(rest)? as usize;
        let message = cut(rest, n)?.to_vec();
        return Ok(Frame { kind, flags, seq: None, last: true, code: Some(code), payload: message });
    }
    let seq = if flags & 0x01 != 0 { Some(word(rest)? as i32) } else { None };
    if flags & 0x04 != 0 {
        word(rest)?;                            // an event number, which these streams do not use
    }
    let n = word(rest)? as usize;
    let body = cut(rest, n)?;
    let payload = if comp == GZIP && !body.is_empty() { gunzip(body).map_err(|e| e.to_string())? } else { body.to_vec() };
    Ok(Frame { kind, flags, seq, last: flags & 0x02 != 0, code: None, payload })
}

// ------------------------------------------------------------------------------------------------- OpenAI, Gemini

/// 16 kHz audio up to 24 kHz, by straight lines between samples: three out for every two in.
#[derive(Default)]
struct Upsample {
    last: Option<i16>,
    at: i32,                    // the next sample out, in thirds of a sample in after `last`
}

impl Upsample {
    fn feed(&mut self, pcm: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(pcm.len() * 3 / 2 + 4);
        for s in pcm.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])) {
            let Some(last) = self.last.replace(s) else { continue };
            while self.at < 3 {
                let v = last as i32 + (s as i32 - last as i32) * self.at / 3;
                out.extend_from_slice(&(v as i16).to_le_bytes());
                self.at += 2;
            }
            self.at -= 3;
        }
        out
    }
}

/// The whole samples of `pcm`, taken out of it; an odd byte stays for the next.
fn samples(pcm: &mut Vec<u8>) -> Vec<u8> {
    let n = pcm.len() & !1;
    pcm.drain(..n).collect()
}

fn base64(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// A message's JSON, sent as text or as bytes.
fn json_of(m: Message, named: &Named) -> Result<Option<Value>, String> {
    let v = match m {
        Message::Text(t) => serde_json::from_str(t.as_str()),
        Message::Binary(b) => serde_json::from_slice(&b),
        _ => return Ok(None),
    };
    v.map(Some).map_err(|_| named.odd())
}

/// OpenAI: the key in the Authorization header, a session.update with the model, the audio's format, the hotwords as
/// keywords, the languages and no turn detection of its own; the audio as base64 at 24 kHz in input_audio_buffer.append
/// messages, input_audio_buffer.commit for the final. Deltas come as the words are heard, the item's whole transcript
/// once it is committed.
struct OpenAi {
    named: Named,
    key: String,
    session: Value,
    up: Upsample,
    finals: String,
    pending: String,
}

impl OpenAi {
    fn new(named: Named, key: &str, context: &str, language: &str) -> OpenAi {
        OpenAi { named, key: key.into(), session: openai_session(context, language), up: Upsample::default(),
                 finals: String::new(), pending: String::new() }
    }

    fn append(&mut self, pcm: &mut Vec<u8>) -> Vec<Message> {
        let all = samples(pcm);
        all.chunks(PIECE).map(|c| {
            let audio = base64(&self.up.feed(c));
            Message::text(json!({"type": "input_audio_buffer.append", "audio": audio}).to_string())
        }).collect()
    }
}

/// OpenAI's session.update: the model, the audio's format, the hotwords as keywords (or a context of other words as
/// a prompt), the language hints, and no turn detection.
fn openai_session(context: &str, language: &str) -> Value {
    let mut t = json!({"model": OPENAI_MODEL});
    let words = hotwords(context);
    if !words.is_empty() {
        t["keywords"] = json!(words);
    } else if !context.trim().is_empty() {
        t["prompt"] = json!(context);
    }
    let hints = hints(language);
    if !hints.is_empty() {
        t["languages"] = json!(hints);
    }
    json!({"type": "session.update", "session": {"type": "transcription", "audio": {"input": {
        "format": {"type": "audio/pcm", "rate": OPENAI_RATE}, "transcription": t, "turn_detection": null}}}})
}

impl Wire for OpenAi {
    fn headers(&self) -> Vec<Header> {
        vec![("Authorization".into(), format!("Bearer {}", self.key)), ("User-Agent".into(), api::USER_AGENT.into())]
    }

    fn opening(&mut self) -> Message {
        Message::text(self.session.to_string())
    }

    fn audio(&mut self, pcm: &mut Vec<u8>) -> Vec<Message> {
        self.append(pcm)
    }

    fn finish(&mut self, pcm: &mut Vec<u8>) -> Vec<Message> {
        let mut out = self.append(pcm);
        pcm.clear();
        out.push(Message::text(json!({"type": "input_audio_buffer.commit"}).to_string()));
        out
    }

    fn ends(&self) -> bool {
        false
    }

    fn read(&mut self, m: Message) -> Result<Heard, String> {
        let Some(v) = json_of(m, &self.named)? else { return Ok(Heard::Nothing) };
        match v["type"].as_str().unwrap_or("") {
            "conversation.item.input_audio_transcription.delta" => {
                self.pending.push_str(v["delta"].as_str().unwrap_or(""));
                Ok(Heard::Words(joined(&self.finals, &self.pending)))
            }
            "conversation.item.input_audio_transcription.completed" => {
                self.finals = joined(&self.finals, v["transcript"].as_str().unwrap_or(""));
                self.pending.clear();
                Ok(Heard::Final(self.finals.clone()))
            }
            "conversation.item.input_audio_transcription.failed" => {
                Err(self.named.said(v["error"]["message"].as_str().unwrap_or("")))
            }
            "error" => {
                let e = &v["error"];
                match e["code"].as_str().unwrap_or("") {
                    "input_audio_buffer_commit_empty" => Ok(Heard::Final(self.finals.clone())),     // too little heard
                    "invalid_api_key" => Err(self.named.refused(401, "")),
                    "insufficient_quota" | "credit_balance_exhausted" => Err(self.named.refused(402, "")),
                    "rate_limit_exceeded" => Err(self.named.refused(429, "")),
                    _ => Err(self.named.said(e["message"].as_str().unwrap_or(""))),
                }
            }
            _ => Ok(Heard::Nothing),             // the session's events, the buffer's
        }
    }
}

/// Gemini: the key in the x-goog-api-key header, a setup message with the model, the hotwords as its vocabulary and no
/// activity detection of its own, then the audio as base64 at 16 kHz between activityStart and activityEnd, which asks
/// for the final. Audio waits for setupComplete. An interim transcription is the turn's words so far, all of them; the
/// input transcription its words heard out, then generationComplete.
struct Gemini {
    named: Named,
    key: String,
    setup: Value,
    ready: bool,                // setupComplete came
    speaking: bool,             // activityStart went, activityEnd not yet
    ending: bool,               // the final is asked for, activityEnd not gone yet
    asked: bool,                // activityEnd went, its words not come yet
    finals: String,
    turn: String,               // the turn's words heard out
    interim: String,            // the turn's words so far
}

impl Gemini {
    fn new(named: Named, key: &str, context: &str) -> Gemini {
        Gemini { named, key: key.into(), setup: gemini_setup(context), ready: false, speaking: false, ending: false,
                 asked: false, finals: String::new(), turn: String::new(), interim: String::new() }
    }

    fn so_far(&self) -> String {
        joined(&self.finals, if self.turn.is_empty() { &self.interim } else { &self.turn })
    }
}

/// Gemini's setup: the model, text out, the hotwords as the transcription's vocabulary, and the turns the client's.
fn gemini_setup(context: &str) -> Value {
    let mut heard = json!({});
    let words = hotwords(context);
    if !words.is_empty() {
        heard["customVocabulary"] = json!(words);
    }
    json!({"setup": {"model": GEMINI_MODEL, "generationConfig": {"responseModalities": ["TEXT"]},
                     "inputAudioTranscription": heard,
                     "realtimeInputConfig": {"automaticActivityDetection": {"disabled": true}}}})
}

fn realtime(input: Value) -> Message {
    Message::text(json!({"realtimeInput": input}).to_string())
}

impl Wire for Gemini {
    fn headers(&self) -> Vec<Header> {
        vec![("x-goog-api-key".into(), self.key.clone()), ("User-Agent".into(), api::USER_AGENT.into())]
    }

    fn opening(&mut self) -> Message {
        Message::text(self.setup.to_string())
    }

    fn audio(&mut self, pcm: &mut Vec<u8>) -> Vec<Message> {
        // the audio after an activity's end waits for its words: begun again at once, Gemini takes the two as one and
        // answers neither until the next end (the microphone goes on after every final)
        if !self.ready || self.asked {
            return Vec::new();
        }
        let all = samples(pcm);
        let mut out = Vec::new();
        if (!all.is_empty() || self.ending) && !self.speaking {
            out.push(realtime(json!({"activityStart": {}})));
            self.speaking = true;
        }
        out.extend(all.chunks(PIECE).map(|c| {
            realtime(json!({"audio": {"data": base64(c), "mimeType": format!("audio/pcm;rate={SR}")}}))
        }));
        if self.ending {
            out.push(realtime(json!({"activityEnd": {}})));
            (self.ending, self.speaking, self.asked) = (false, false, true);
        }
        out
    }

    fn finish(&mut self, pcm: &mut Vec<u8>) -> Vec<Message> {
        self.ending = true;
        self.audio(pcm)
    }

    fn ends(&self) -> bool {
        false
    }

    fn read(&mut self, m: Message) -> Result<Heard, String> {
        let Some(v) = json_of(m, &self.named)? else { return Ok(Heard::Nothing) };
        if v.get("setupComplete").is_some() {
            self.ready = true;
            return Ok(Heard::Nothing);
        }
        let c = &v["serverContent"];
        let mut changed = false;
        if let Some(t) = c["interimInputTranscription"]["text"].as_str() {
            (self.interim, changed) = (t.trim().to_string(), true);
        }
        if let Some(t) = c["inputTranscription"]["text"].as_str() {
            self.turn.push_str(t);
            changed = true;
        }
        if self.asked && (c["generationComplete"] == true || c["turnComplete"] == true) {
            self.finals = self.so_far();
            (self.turn, self.interim, self.asked) = (String::new(), String::new(), false);
            return Ok(Heard::Final(self.finals.clone()));
        }
        Ok(if changed { Heard::Words(self.so_far()) } else { Heard::Nothing })
    }
}

// --------------------------------------------------------------------------------- a server of the user's own

/// A server of the user's own, QVoice's protocol: {"type": "start", "context", "language"} (the language null when
/// none is named), the audio as binary messages, {"type": "finish"} for the final, or {"type": "cancel"} to give the
/// stream up. It answers {"type": "ready", "session"}, then {"type": "partial", "text"} with all the words so far,
/// and {"type": "final", "text"}, or {"type": "error", "message"}; it closes the stream after either. A final ends
/// the stream, so words after it come on a new one, after the ones before.
struct Server {
    named: Named,
    start: Value,
    carried: String,            // the words of the streams before this one
}

impl Server {
    fn new(named: Named, context: &str, language: &str) -> Server {
        let language = if language.trim().is_empty() { Value::Null } else { json!(language.trim()) };
        let start = json!({"type": "start", "context": context, "language": language});
        Server { named, start, carried: String::new() }
    }
}

impl Wire for Server {
    fn headers(&self) -> Vec<Header> {
        vec![("User-Agent".into(), api::USER_AGENT.into())]
    }

    fn opening(&mut self) -> Message {
        Message::text(self.start.to_string())
    }

    fn audio(&mut self, pcm: &mut Vec<u8>) -> Vec<Message> {
        let all = std::mem::take(pcm);
        all.chunks(PIECE).map(|c| Message::binary(c.to_vec())).collect()
    }

    fn finish(&mut self, pcm: &mut Vec<u8>) -> Vec<Message> {
        let mut out = self.audio(pcm);
        out.push(Message::text(json!({"type": "finish"}).to_string()));
        out
    }

    fn ends(&self) -> bool {
        true
    }

    fn read(&mut self, m: Message) -> Result<Heard, String> {
        let text = match m {
            Message::Text(text) => text,
            Message::Binary(_) => return Err(self.named.odd()),
            _ => return Ok(Heard::Nothing),
        };
        let v: Value = serde_json::from_str(text.as_str()).map_err(|_| self.named.odd())?;
        let words = joined(&self.carried, v["text"].as_str().unwrap_or(""));
        match v["type"].as_str() {
            Some("partial") => Ok(Heard::Words(words)),
            Some("final") => {
                self.carried.clone_from(&words);
                Ok(Heard::Final(words))
            }
            Some("error") => Err(self.named.said(v["message"].as_str().unwrap_or(""))),
            _ => Ok(Heard::Nothing),             // ready, and whatever a newer server says besides
        }
    }

    fn leaving(&self) -> Option<Message> {
        Some(Message::text(json!({"type": "cancel"}).to_string()))
    }
}

// -------------------------------------------------------------------------------------------------- the utterance

/// An utterance heard by a hosted API: the gateway's side (Take) and the connection's thread share this.
struct Shared {
    named: Named,
    secrets: Vec<String>,       // blanked out of whatever the user is told
    waits: Waits,
    state: Mutex<State>,
    moved: Condvar,             // either side changed something
}

#[derive(Default)]
struct State {
    pcm: Vec<u8>,               // audio added, not taken by the connection yet
    heard: bool,                // whether any audio was added
    stir: u64,                  // counts what the gateway's side did, for the connection to wake to
    text: String,               // the words so far
    fresh: bool,                // whether they changed since a decode gave them
    asked: u64,                 // finals asked for, counted up
    done: u64,                  // the last of them answered
    last: String,               // the words the last final had
    sent: Option<(u64, Instant)>,  // the final the last finalize asks for, and when it went
    final_n: u64,               // the decode number of the last final asked for
    resumed: bool,              // that final cancelled since: the user spoke on
    voided: u64,                // decodes up to this number are not wanted
    failed: Option<String>,
    closed: bool,
}

impl Shared {
    fn stirred(&self, change: impl FnOnce(&mut State)) {
        let mut st = lock(&self.state);
        change(&mut st);
        st.stir += 1;
        self.moved.notify_all();
    }

    fn words(&self, text: String) {
        let mut st = lock(&self.state);
        if text != st.text {
            st.text = text;
            st.fresh = true;
        }
    }

    /// Final `k` (and those before it) answered with these words.
    fn answered(&self, k: u64, text: Option<String>) {
        let mut st = lock(&self.state);
        if let Some(t) = text {
            st.fresh |= t != st.text;
            st.text = t;
        }
        st.last = st.text.clone();
        st.done = st.done.max(k);
        self.moved.notify_all();
    }

    /// The finalize asking for final `k` went now: its answer is waited for from now on.
    fn asking(&self, k: u64) {
        lock(&self.state).sent = Some((k, Instant::now()));
        self.moved.notify_all();
    }

    fn fail(&self, why: String) {
        let why = self.secrets.iter().fold(why, |w, s| w.replace(s.as_str(), "***"));
        let mut st = lock(&self.state);
        st.failed.get_or_insert(why);
        self.moved.notify_all();
    }
}

/// The gateway's side of an utterance heard by a hosted API. Let go, its connection closes.
pub struct Cloud {
    shared: Arc<Shared>,
}

impl Cloud {
    fn start(named: Named, url: &str, wire: Box<dyn Wire>, secrets: Vec<String>, waits: Waits) -> Cloud {
        let shared = Arc::new(Shared { named, secrets, waits, state: Mutex::default(), moved: Condvar::new() });
        let (sh, url) = (shared.clone(), url.to_string());
        let started = std::thread::Builder::new().name("speech".into()).spawn(move || connection(sh, url, wire));
        if started.is_err() {
            shared.fail(format!("the connection to {} could not be started", shared.named.title));
        }
        Cloud { shared }
    }
}

impl Drop for Cloud {
    fn drop(&mut self) {
        self.shared.stirred(|st| st.closed = true);
    }
}

impl Take for Cloud {
    fn add(&self, pcm: &[u8]) {
        if !pcm.is_empty() {
            self.shared.stirred(|st| {
                st.pcm.extend_from_slice(pcm);
                st.heard = true;
            });
        }
    }

    /// New words came since a decode gave them, or the stream failed (a decode says why).
    fn due(&self) -> bool {
        let st = lock(&self.shared.state);
        st.fresh || st.failed.is_some()
    }

    fn cancel(&self, n: u64) {
        self.shared.stirred(|st| {
            st.voided = st.voided.max(n);
            if st.final_n > 0 && n >= st.final_n {
                st.resumed = true;
            }
        });
    }

    fn decode(&self, n: u64, last: bool) -> Result<String, Failed> {
        let sh = &self.shared;
        let mut st = lock(&sh.state);
        if st.voided >= n {
            return Err(Failed::Cancelled);
        }
        if let Some(e) = &st.failed {
            return Err(Failed::Error(e.clone()));
        }
        if !last || !st.heard {
            st.fresh = false;
            return Ok(if last { String::new() } else { st.text.clone() });
        }
        st.asked += 1;
        let (mine, began) = (st.asked, Instant::now());
        (st.final_n, st.resumed) = (n, false);
        st.stir += 1;
        sh.moved.notify_all();
        loop {
            if st.done >= mine {
                st.fresh = false;
                return Ok(st.last.clone());
            }
            if st.voided >= n {
                return Err(Failed::Cancelled);
            }
            if let Some(e) = &st.failed {
                return Err(Failed::Error(e.clone()));
            }
            let until = match st.sent {
                Some((k, at)) if k >= mine => at + api::secs(sh.waits.last),
                _ => began + api::secs(sh.waits.open + sh.waits.last),     // the stream may be opening yet
            };
            let now = Instant::now();
            if now >= until {
                let why = sh.named.late();
                st.failed = Some(why.clone());
                st.stir += 1;
                sh.moved.notify_all();
                return Err(Failed::Error(why));
            }
            st = sh.moved.wait_timeout(st, until - now).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

/// The connection's thread: the stream opened once audio comes, the audio sent as it comes, the finals asked for,
/// and what the API says read, until the utterance is let go or the stream fails.
fn connection(sh: Arc<Shared>, url: String, mut wire: Box<dyn Wire>) {
    let mut ws = None;
    if let Err(why) = drive(&sh, &url, &mut *wire, &mut ws) {
        sh.fail(why);
    }
    if let Some(mut s) = ws {
        if let Some(m) = wire.leaving() {
            let _ = put(&mut s, vec![m], &sh.named);
        }
        api::close(s);
    }
}

/// Messages written to the stream, then as much of them as goes now; the rest goes with the next.
fn put(ws: &mut WebSocket<Conn>, out: Vec<Message>, named: &Named) -> Result<(), String> {
    let blocked = |e: &tungstenite::Error| matches!(e, tungstenite::Error::Io(e) if e.kind() == io::ErrorKind::WouldBlock);
    for m in out {
        match ws.write(m) {
            Err(e) if !blocked(&e) => return Err(named.closed()),
            _ => {}
        }
    }
    match ws.flush() {
        Err(e) if !blocked(&e) => Err(named.closed()),
        _ => Ok(()),
    }
}

fn drive(sh: &Shared, url: &str, wire: &mut dyn Wire, ws: &mut Option<WebSocket<Conn>>) -> Result<(), String> {
    let named = &sh.named;
    let mut pcm = Vec::new();
    let (mut seen, mut done, mut inflight, mut since, mut opened, mut busy) = (0, 0, None::<u64>, false, false, true);
    loop {
        let (asked, resumed) = {
            let mut st = lock(&sh.state);
            if !busy {
                st = sh.moved.wait_timeout_while(st, POLL, |s| s.stir == seen).unwrap_or_else(|e| e.into_inner()).0;
            }
            seen = st.stir;
            pcm.append(&mut st.pcm);
            if st.closed || st.failed.is_some() {
                return Ok(());
            }
            (st.asked, st.resumed)
        };
        busy = false;
        // A stream for the audio waiting: the first, or after a final that ended the one before, once the user spoke on
        // or another final is asked for (the silence after a final alone opens none).
        if ws.is_none() && !pcm.is_empty() && (!opened || resumed || asked > done) {
            let mut s = api::websocket(url, &wire.headers(), sh.waits.open).map_err(|e| named.lost(&e))?;
            let _ = s.get_ref().tcp().set_nonblocking(true);
            put(&mut s, vec![wire.opening()], named)?;
            (*ws, opened, busy) = (Some(s), true, true);
        }
        let mut out = Vec::new();
        if asked > done && inflight.is_none() {
            if !since && pcm.is_empty() {
                done = asked;                       // nothing was heard since the last final: it stands
                sh.answered(done, None);
            } else if ws.is_some() {
                out = wire.finish(&mut pcm);
                (inflight, since) = (Some(asked), false);
                sh.asking(asked);
            }
        } else if ws.is_some() && !(wire.ends() && inflight.is_some()) {
            out = wire.audio(&mut pcm);
            since |= !out.is_empty();
        }
        let Some(s) = ws.as_mut() else { continue };
        busy |= !out.is_empty();
        put(s, out, named)?;
        let mut ended = false;
        while !ended {
            let m = match s.read() {
                Ok(m @ (Message::Text(_) | Message::Binary(_))) => m,
                Ok(Message::Close(Some(f))) if f.code != CloseCode::Normal && !f.reason.is_empty() => {
                    return Err(named.said(&f.reason));
                }
                Ok(Message::Close(_)) | Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                    return Err(named.closed());
                }
                Ok(_) => continue,                  // a ping, answered at the next write
                Err(tungstenite::Error::Io(e)) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => return Err(named.closed()),
            };
            busy = true;
            match wire.read(m)? {
                Heard::Nothing => {}
                Heard::Words(text) => sh.words(text),
                Heard::Final(text) => match inflight.take() {
                    Some(k) => {
                        done = k;
                        sh.answered(done, Some(text));
                        ended = wire.ends();
                    }
                    None => sh.words(text),
                },
            }
        }
        if ended {
            ws.take().into_iter().for_each(api::close);
        }
    }
}
