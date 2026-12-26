//! What the assistant gets to read for a question (FR-MEM-005/009), with and without the notes
//! the best hits link to: does every fact a case needs reach the context?
//!   cargo run --release -p pla-core --example retrieval_eval -- <label> [--no-memory] [--fixture=<vault.json>] [--found=<tokens>]
//! The fixture's `memory` is written to a temp vault as the assistant's memory files and loaded, so
//! the memory block's tokens come out of the found share; `--no-memory` passes an empty memory.
//! `--found` gives the found text at most so many tokens, as on the phone (`qa::context::Limits`).
//! Vault and cases: `tests/retrieval/vault.json`, or an older copy of it with `--fixture`.
//! With PLA_LLAMA_SERVER and PLA_EMBED_MODEL set (EmbeddingGemma) it measures the hybrid search too;
//! without them, keywords alone.
//! Results: `research/retrieval-eval/results/<label>.jsonl`, and a summary per category. A `none`
//! case has no fact to find, so it never fails; those cases have a table of their own, with how much
//! the model is given to read (found tokens, source notes).

#[path = "memory_fixture/mod.rs"]
mod memory_fixture;

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use chrono::{DateTime, FixedOffset};
use pla_core::index::key;
use pla_core::llm::{ModelHost, ServerConfig};
use pla_core::memory::{self, Embedder};
use pla_core::qa::context::{build_with, Limits, LINKED};
use pla_core::util::tokens;
use serde_json::{json, Value};

fn now() -> DateTime<FixedOffset> {
    DateTime::parse_from_rfc3339("2026-10-18T12:00:00+03:00").unwrap()
}

fn embedder() -> Option<ModelHost> {
    let bin = PathBuf::from(std::env::var("PLA_LLAMA_SERVER").ok()?);
    let model = PathBuf::from(std::env::var("PLA_EMBED_MODEL").ok()?);
    Some(ModelHost::new(ServerConfig::embedding(bin, model), Duration::from_secs(600)))
}

/// The categories with facts to find, as the tables show them.
const CATS: [(&str, &str); 4] = [("linked", "Bağlı"), ("direct", "Doğrudan"), ("paraphrase", "Başka sözle"), ("plain", "Günlük")];

/// One case in one mode.
struct Row<'a> {
    mode: &'a str,
    id: &'a str,
    cat: &'a str,
    lang: &'a str,
    pass: bool,
    found: usize,
    sources: usize,
    took: Duration,
}

/// "passed/all" of the rows.
fn score<'a>(rows: impl Iterator<Item = &'a Row<'a>>) -> String {
    let (pass, all) = rows.fold((0, 0), |(p, n), r| (p + usize::from(r.pass), n + 1));
    format!("{pass}/{all}")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if let Some(flag) =
        std::env::args().skip(1).find(|a| a.starts_with('-') && a != "--no-memory" && !a.starts_with("--fixture=") && !a.starts_with("--found="))
    {
        return Err(format!("unknown flag {flag}; usage: retrieval_eval <label> [--no-memory] [--fixture=<vault.json>] [--found=<tokens>]").into());
    }
    let with_memory = !std::env::args().any(|a| a == "--no-memory");
    let label = std::env::args().skip(1).find(|a| !a.starts_with("--")).unwrap_or_else(|| "run".into());
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let fixture_path =
        std::env::args().find_map(|a| a.strip_prefix("--fixture=").map(PathBuf::from)).unwrap_or_else(|| root.join("tests/retrieval/vault.json"));
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(fixture_path)?)?;
    let pad: Vec<&str> = fixture["pad"].as_array().unwrap().iter().map(|p| p.as_str().unwrap()).collect();

    let tmp = tempfile::tempdir()?;
    // a real vault for the memory files; the notes live in the index only, as before
    std::fs::create_dir_all(tmp.path().join("kasa"))?;
    let vault = pla_core::vault::open_vault(&tmp.path().join("kasa"))?;
    let memory_folder = vault.config.folders.memory.clone();
    let recall = if with_memory && fixture["memory"].is_object() {
        memory_fixture::write_memory(&vault.root.join(&memory_folder), &fixture["memory"])?;
        pla_core::recall::load(&vault)
    } else {
        pla_core::recall::Recall::default()
    };
    println!(
        "memory: {} (about {}, rules {}, state {}, people {}; warnings {:?})",
        if with_memory { "on" } else { "off" },
        recall.about.len(),
        recall.rules.len(),
        recall.state.len(),
        recall.people.len(),
        recall.warnings
    );
    let dbs_dir = tmp.path().join("data");
    std::fs::create_dir_all(&dbs_dir)?;
    let dbs = pla_core::db::open_databases(&dbs_dir)?;
    let ms = now().timestamp_millis();
    for (i, n) in fixture["notes"].as_array().unwrap().iter().enumerate() {
        let mut text = n["text"].as_str().unwrap().to_owned();
        // filler paragraphs so notes are as long as real ones and the found share has to choose
        for k in 0..n["pad"].as_u64().unwrap_or(0) as usize {
            text.push_str("\n\n");
            text.push_str(pad[(i * 3 + k) % pad.len()]);
        }
        let mtime = ms - (n["age_days"].as_f64().unwrap() * 86_400_000.0) as i64;
        pla_core::index::index_note(&dbs.cache, n["path"].as_str().unwrap(), &text, mtime, text.len() as i64)?;
    }

    // generated dailies, older than the hand-written ones; the same every run (a fixed LCG)
    let daily = &fixture["daily"];
    let lines: Vec<&str> = daily["lines"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect();
    let mut seed: u64 = 7;
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((seed >> 33) as usize) % n
    };
    let days = daily["days"].as_u64().unwrap() as i64;
    for d in 0..days {
        let age = 20 + d;
        let day = (now() - chrono::Duration::days(age)).format("%Y-%m-%d").to_string();
        let count = 2 + next(3);
        let body: Vec<&str> = (0..count).map(|_| lines[next(lines.len())]).collect();
        let text = format!("# {day}\n\n{}", body.join("\n\n"));
        pla_core::index::index_note(&dbs.cache, &format!("daily/gen/{day}.md"), &text, ms - age * 86_400_000, text.len() as i64)?;
    }

    let stop = AtomicBool::new(false);
    let mut host = embedder();
    if let Some(h) = host.as_mut() {
        let t = Instant::now();
        let r = memory::embed_pending(&dbs.cache, h, 16, Instant::now() + Duration::from_secs(600), &stop)?;
        println!("embedded {} chunks in {:.1} s ({} left)", r.embedded, t.elapsed().as_secs_f64(), r.left);
    } else {
        println!("PLA_LLAMA_SERVER / PLA_EMBED_MODEL not set: keywords only");
    }
    let model_id = host.as_ref().map(|h| h.model_id().to_owned()).unwrap_or_default();

    let most_found = std::env::args().find_map(|a| a.strip_prefix("--found=")?.parse().ok()).unwrap_or(usize::MAX);
    let mut modes: Vec<(&str, bool, usize)> = vec![("kelime", false, 0), ("kelime+bag", false, LINKED)];
    if host.is_some() {
        modes.extend([("hibrit", true, 0), ("hibrit+bag", true, LINKED)]);
    }
    let out_dir = root.join("../../research/retrieval-eval/results");
    std::fs::create_dir_all(&out_dir)?;
    let mut out = std::fs::File::create(out_dir.join(format!("{label}.jsonl")))?;
    let mut rows: Vec<Row> = Vec::new();
    for case in fixture["cases"].as_array().unwrap() {
        let q = case["q"].as_str().unwrap();
        let (id, cat) = (case["id"].as_str().unwrap(), case["cat"].as_str().unwrap());
        assert!(cat == "none" || CATS.iter().any(|(c, _)| *c == cat), "{id}: unknown category {cat}");
        let vector = match host.as_mut() {
            Some(h) => Some(h.embed(&[memory::query_text(q)], &stop)?.remove(0)),
            None => None,
        };
        for (name, hybrid, linked) in &modes {
            let memory = if *hybrid { vector.as_deref().map(|v| (v, model_id.as_str())) } else { None };
            let t = Instant::now();
            let ctx = build_with(&dbs.cache, q, &[], now(), memory, "reports", Limits { linked: *linked, found: most_found }, &recall, &memory_folder)?;
            let took = t.elapsed();
            let read = key(&format!("{}\n{}", ctx.recent, ctx.found));
            let missing: Vec<&str> = case["facts"].as_array().unwrap().iter().map(|f| f.as_str().unwrap()).filter(|f| !read.contains(&key(f))).collect();
            let pass = missing.is_empty();
            let found = tokens(&ctx.found);
            let mut line = json!({"id": id, "cat": cat, "mode": name, "pass": pass, "missing": missing, "sources": ctx.sources, "found_tokens": found});
            if cat == "none" {
                line["memory_tokens"] = json!(tokens(&ctx.memory));
            }
            writeln!(out, "{line}")?;
            rows.push(Row { mode: name, id, cat, lang: case["lang"].as_str().unwrap_or(""), pass, found, sources: ctx.sources.len(), took });
            if !pass {
                println!("  {name:11} FAIL {:22} missing {missing:?} | sources {:?}", id, ctx.sources);
            }
        }
    }

    println!("\n| Mod | {} | Toplam | Ort. bulunan token | Ort. süre |", CATS.map(|(_, title)| title).join(" | "));
    println!("| --- | --- | --- | --- | --- | --- | --- | --- |");
    for (mode, ..) in &modes {
        let of: Vec<&Row> = rows.iter().filter(|r| r.mode == *mode && r.cat != "none").collect();
        let cats = CATS.map(|(cat, _)| score(of.iter().copied().filter(|r| r.cat == cat)));
        let found: usize = of.iter().map(|r| r.found).sum();
        let took: Duration = of.iter().map(|r| r.took).sum();
        let n = of.len().max(1);
        println!("| {mode} | {} | {} | {} | {:.1} ms |", cats.join(" | "), score(of.iter().copied()), found / n, took.as_secs_f64() * 1000.0 / n as f64);
    }

    println!("\n| Mod | Başka sözle, TR | Başka sözle, EN |\n| --- | --- | --- |");
    for (mode, ..) in &modes {
        let lang = |l: &str| score(rows.iter().filter(|r| r.mode == *mode && r.cat == "paraphrase" && r.lang == l));
        println!("| {mode} | {} | {} |", lang("tr"), lang("en"));
    }

    println!("\n| Mod | `none` vakaları | Ort. bulunan token | Ort. kaynak not |\n| --- | --- | --- | --- |");
    for (mode, ..) in &modes {
        let of: Vec<&Row> = rows.iter().filter(|r| r.mode == *mode && r.cat == "none").collect();
        let n = of.len().max(1);
        let (found, sources) = of.iter().fold((0, 0), |(f, s), r| (f + r.found, s + r.sources));
        println!("| {mode} | {} | {} | {:.1} |", of.len(), found / n, sources as f64 / n as f64);
    }

    if host.is_some() {
        println!("\nhibrit+bag against kelime+bag, the same cases:");
        for (cat, _) in CATS {
            let ids = |better: &str, worse: &str| -> Vec<&str> {
                let passed = |mode: &str, id: &str| rows.iter().any(|r| r.mode == mode && r.id == id && r.pass);
                rows.iter().filter(|r| r.mode == better && r.cat == cat && r.pass && !passed(worse, r.id)).map(|r| r.id).collect()
            };
            println!("  {cat}: gained {:?}, lost {:?}", ids("hibrit+bag", "kelime+bag"), ids("kelime+bag", "hibrit+bag"));
        }
    }
    println!(
        "
memory block: {} tokens",
        tokens(&pla_core::recall::block(&recall))
    );
    Ok(())
}
