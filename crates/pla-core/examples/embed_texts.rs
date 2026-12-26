//! The texts the indexer would embed for a data set made by `make_reference`, one JSON string a line
//! (mobile M6 Task 6.6: how many chunks a vault has, and real chunks to time on the phone).
//!   cargo run --release -p pla-core --example embed_texts -- <reference out dir> > texts.jsonl

use std::path::PathBuf;

use pla_core::memory::document_text;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = PathBuf::from(std::env::args().nth(1).ok_or("usage: embed_texts <reference out dir>")?);
    let vault = pla_core::vault::open_vault(&out.join("vault"))?;
    let fresh = tempfile::tempdir()?;
    let cache = pla_core::db::open_databases(fresh.path())?.cache;
    pla_core::index::sync_vault(&cache, &vault.root)?;
    let mut rows = cache.prepare(
        "SELECT coalesce(n.title, ''), c.heading, c.text FROM chunk c LEFT JOIN note_index n ON n.note_path = c.note_path ORDER BY c.chunk_id",
    )?;
    let texts = rows.query_map([], |r| Ok(document_text(&r.get::<_, String>(0)?, &r.get::<_, String>(1)?, &r.get::<_, String>(2)?)))?;
    for text in texts {
        println!("{}", serde_json::to_string(&text?)?);
    }
    Ok(())
}
