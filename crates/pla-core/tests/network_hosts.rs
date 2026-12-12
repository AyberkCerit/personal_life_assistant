//! MOB-PRV-001 (mobile M3 Task 3.2): PLA talks to the internet only to download a model. The only
//! code that opens connections is the downloader (to allow-listed hosts) and `llm.rs` (to its own
//! llama-server on 127.0.0.1); any other file that does fails here, so it is seen in review.

use std::path::Path;

const NETWORK: [&str; 5] = ["ureq::", "reqwest::", "TcpStream::connect", "UdpSocket::bind", "hyper::"];
const ALLOWED: [&str; 2] = ["src/models/download.rs", "src/llm.rs"];

fn sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|x| x == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn no_code_outside_the_downloader_opens_network_connections() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    sources(&root.join("src"), &mut files);
    assert!(files.len() > 20, "the crate's sources were found");
    let offenders: Vec<String> = files
        .iter()
        .filter(|f| !ALLOWED.iter().any(|a| f.ends_with(a)))
        .filter(|f| {
            let text = std::fs::read_to_string(f).unwrap();
            NETWORK.iter().any(|n| text.contains(n))
        })
        .map(|f| f.strip_prefix(root).unwrap().display().to_string())
        .collect();
    assert!(offenders.is_empty(), "network code outside the downloader: {offenders:?}");
}
