use serde_json::json;
use std::io::{BufWriter, Write};
use std::path::Path;

/// The early title is outside the tail window; the renames are past the head cutoff.
pub fn write(projects: &Path, id: &str) {
    let dir = projects.join("-nonexistent-sample-index");
    std::fs::create_dir_all(&dir).unwrap();
    let mut file =
        BufWriter::new(std::fs::File::create_new(dir.join(format!("{id}.jsonl"))).unwrap());
    let mut line = |event| writeln!(file, "{event}").unwrap();
    line(
        json!({"type":"user","promptSource":"typed","cwd":"/nonexistent/sample-index",
        "message":{"content":"Check the sample index"}}),
    );
    line(json!({"type":"ai-title","aiTitle":"Index draft"}));
    line(json!({"type":"custom-title","customTitle":"First pass"}));
    let progress = json!({"type":"progress","data":".".repeat(128)});
    for _ in 0..512 {
        line(progress.clone());
    }
    line(json!({"type":"custom-title","customTitle":"Index review"}));
    line(json!({"type":"custom-title","customTitle":"Index audit"}));
    line(json!({"type":"custom-title","customTitle":""}));
    line(json!({"type":"progress","data":{"type":"custom-title","customTitle":"Not a rename"}}));
    file.flush().unwrap();
}
