//! Offline research and live entries share these native, closed-bar decisions.
pub mod diagnostics;
pub mod evidence;
pub mod montecarlo;
pub mod portfolio;
pub mod scorecard;
pub mod selection;
pub mod setups;
pub mod smt;
#[cfg(test)]
mod tests;
pub mod validation;

/// Both HTTP and file clients receive the exact same native report contract.
pub fn report(input: serde_json::Value) -> Result<serde_json::Value, String> {
    use sha2::{Digest, Sha256};
    let digest = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&input).map_err(|e| e.to_string())?)
    );
    let mut result = if input.get("candidates").is_some() {
        let request =
            serde_json::from_value(input).map_err(|e| format!("validation input: {e}"))?;
        serde_json::to_value(validation::run(&request)?).map_err(|e| e.to_string())?
    } else {
        let request = serde_json::from_value(input).map_err(|e| format!("portfolio input: {e}"))?;
        serde_json::to_value(portfolio::run(&request)?).map_err(|e| e.to_string())?
    };
    result["input_sha256"] = serde_json::json!(digest);
    let mut sources = Sha256::new();
    for source in [
        include_str!("portfolio.rs"),
        include_str!("diagnostics.rs"),
        include_str!("setups.rs"),
        include_str!("validation.rs"),
        include_str!("../rules/strategy.rs"),
        include_str!("../execution.rs"),
        include_str!("../model.rs"),
        include_str!("../markup/mod.rs"),
        include_str!("../markup/periods.rs"),
        include_str!("../rules/exits.rs"),
        include_str!("../rules/confirm.rs"),
        include_str!("../rules/layering.rs"),
        include_str!("../rules/breakeven.rs"),
        include_str!("../rules/trailing.rs"),
        include_str!("../rules/h1_against.rs"),
        include_str!("../markup/gaps.rs"),
        include_str!("../markup/levels.rs"),
        include_str!("../markup/ranker.rs"),
        include_str!("../markup/structure.rs"),
        include_str!("../markup/swings.rs"),
        include_str!("../markup/trendlines.rs"),
        include_str!("../deterministic/mod.rs"),
        include_str!("../../native/gd_deterministic.c"),
        include_str!("../../native/gd_deterministic.h"),
    ] {
        sources.update(source.as_bytes());
        sources.update([0]);
    }
    result["source_sha256"] = serde_json::json!(format!("{:x}", sources.finalize()));
    result["platform"] = serde_json::json!(format!(
        "{}-{}",
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    result["engine_version"] = serde_json::json!(env!("CARGO_PKG_VERSION"));
    Ok(result)
}
