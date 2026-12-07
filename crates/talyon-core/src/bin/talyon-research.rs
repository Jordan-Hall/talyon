//! File-only research CLI. No host startup, credentials or network calls.
use std::path::Path;
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        return Err("Usage: gd-research INPUT.json OUTPUT.json (offline only)".into());
    }
    if Path::new(&args[2]).exists() {
        return Err("output already exists; choose a new report path".into());
    }
    let bytes = std::fs::read(&args[1]).map_err(|e| e.to_string())?;
    let input = serde_json::from_slice(&bytes).map_err(|e| format!("input: {e}"))?;
    let report = talyon_core::research::report(input)?;
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&args[2])
        .map_err(|e| e.to_string())?;
    file.write_all(&serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    file.sync_all().map_err(|e| e.to_string())?;
    println!("Offline report written: {}", args[2]);
    Ok(())
}
