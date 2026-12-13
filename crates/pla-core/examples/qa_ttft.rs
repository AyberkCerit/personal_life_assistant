//! Where the phone's assistant time goes (mobile M3 Task 3.12): the questions of
//! `research/mobile-spike/m3-assistant.py`, asked through the app's own engine against a running
//! llama-server (on the phone: `adb forward`), with llama-server's prompt timings for each request.
//!   cargo run --release -p pla-core --example qa_ttft -- <vault folder> <database folder> [url] [--full]
//! The phone's shorter prompt (`engine::set_compact`) unless `--full` asks for the desktop's.
//! `--remember` sends the memory request the app makes after each answer (it takes the model's
//! slot), `--no-warm` leaves out the read-ahead of the opened panel, and `--rewarm` reads the shared prompt again after it, as the app does.
//! The databases are copied to a temporary folder first; the vault is only read (the questions
//! call no writing tool). `url` defaults to http://127.0.0.1:18765.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use pla_core::llm::LlmError;
use pla_core::qa::ChatModel;
use serde_json::Value;

const QUESTIONS: [&str; 6] = [
    "Merhaba",
    "Bugün hangi görevlerim var?",
    "Bu hafta neler yapmam gerekiyor?",
    "Kısa bir not almanın en iyi yolu nedir?",
    "Pazartesi ne yapmıştım?",
    "Bir toplantıdan önce nasıl hazırlanırım, iki cümleyle anlatır mısın?",
];

struct Probe {
    agent: ureq::Agent,
    url: String,
    /// Prompt time of this question's requests until its first answer token, ms.
    to_first: f64,
}

impl Probe {
    fn post(&mut self, kind: &str, body: &Value) -> Result<String, LlmError> {
        let mut body = body.clone();
        body["stream"] = Value::Bool(false);
        let t = Instant::now();
        let mut r = self.agent.post(format!("{}/v1/chat/completions", self.url)).send_json(&body).map_err(|e| LlmError::Http(e.to_string()))?;
        let v: Value = r.body_mut().read_json().map_err(|e| LlmError::Http(e.to_string()))?;
        let tm = &v["timings"];
        let wall = t.elapsed().as_secs_f64() * 1000.0;
        let prompt_ms = tm["prompt_ms"].as_f64().unwrap_or(0.0);
        let first_ms = if tm["predicted_n"].as_u64().unwrap_or(0) > 0 {
            tm["predicted_ms"].as_f64().unwrap_or(0.0) / tm["predicted_n"].as_f64().unwrap_or(1.0)
        } else {
            0.0
        };
        // a decision is waited for whole; an answer only to its first token
        self.to_first += if kind == "answer" { prompt_ms + first_ms } else { wall };
        println!(
            "  {kind:7} wall {wall:7.0} ms | prompt {:5} new (cached {:5}) {prompt_ms:7.0} ms {:5.1} tok/s | gen {:4} tok {:6.0} ms",
            tm["prompt_n"],
            tm["cache_n"],
            tm["prompt_per_second"].as_f64().unwrap_or(0.0),
            tm["predicted_n"],
            tm["predicted_ms"].as_f64().unwrap_or(0.0),
        );
        Ok(v["choices"][0]["message"]["content"].as_str().unwrap_or_default().to_owned())
    }
}

impl ChatModel for Probe {
    fn complete(&mut self, body: &Value, _: &AtomicBool) -> Result<String, LlmError> {
        self.post(if body["max_tokens"] == 1 { "warm" } else { "decide" }, body)
    }
    fn stream(&mut self, body: &Value, _: &AtomicBool, on_token: &mut dyn FnMut(&str)) -> Result<String, LlmError> {
        let text = self.post("answer", body)?;
        on_token(&text);
        Ok(text)
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    pla_core::qa::engine::set_compact(!std::env::args().any(|a| a == "--full"));
    let mut args = std::env::args().skip(1).filter(|a| !a.starts_with("--"));
    let vault_dir = PathBuf::from(args.next().ok_or("usage: qa_ttft <vault folder> <database folder> [url]")?);
    let db_dir = PathBuf::from(args.next().ok_or("usage: qa_ttft <vault folder> <database folder> [url]")?);
    let url = args.next().unwrap_or_else(|| "http://127.0.0.1:18765".into());

    let tmp = tempfile::tempdir()?;
    for entry in std::fs::read_dir(&db_dir)? {
        let p = entry?.path();
        if p.file_name().is_some_and(|n| n.to_string_lossy().contains(".db")) {
            std::fs::copy(&p, tmp.path().join(p.file_name().unwrap()))?;
        }
    }
    let vault = pla_core::vault::open_vault(&vault_dir)?;
    let dbs = pla_core::db::open_databases(tmp.path())?;
    let now = chrono::Local::now().fixed_offset();
    let recall = pla_core::recall::load(&vault);
    let persona = pla_core::settings::Persona::default();

    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(900))).build().into();
    let mut probe = Probe { agent, url, to_first: 0.0 };

    println!("-- read-ahead (the panel opens)");
    if !std::env::args().any(|a| a == "--no-warm") {
        pla_core::qa::engine::warm(&mut probe, &dbs.cache, &persona, now, &recall, &vault.config.folders.memory, &AtomicBool::new(false))?;
    }

    let env = pla_core::qa::tools::ToolEnv { vault: &vault, pla: &dbs.pla, cache: &dbs.cache, now, validation: Default::default() };
    let mut rows = Vec::new();
    for q in QUESTIONS {
        println!("-- {q}");
        probe.to_first = 0.0;
        let r = pla_core::qa::engine::answer(
            &mut probe,
            &env,
            &pla_core::qa::engine::Question { text: q, turns: &[], memory: None, recall: Some(&recall), ui_lang: "tr", persona: &persona },
            &AtomicBool::new(false),
            &mut |_| {},
        );
        let (tools, text) = match &r {
            Ok(a) => (a.tools.iter().map(|c| c.tool.clone()).collect::<Vec<_>>(), a.text.clone()),
            Err(e) => (Vec::new(), format!("ERROR {e}")),
        };
        println!("   first token after {:.1} s, tools {tools:?}\n   answer: {}", probe.to_first / 1000.0, text.replace('\n', " "));
        if std::env::args().any(|a| a == "--remember") {
            let body = pla_core::recall::extract::request(q, None, &pla_core::recall::extract::known_topics(&recall), &[], pla_core::lang::Lang::Tr);
            probe.post("remember", &body)?;
            if std::env::args().any(|a| a == "--rewarm") {
                pla_core::qa::engine::warm(&mut probe, &dbs.cache, &persona, now, &recall, &vault.config.folders.memory, &AtomicBool::new(false))?;
            }
        }
        rows.push(serde_json::json!({ "question": q, "first_token_s": (probe.to_first / 100.0).round() / 10.0, "tools": tools, "answer": text }));
    }
    println!("{}", serde_json::to_string_pretty(&rows)?);
    Ok(())
}
