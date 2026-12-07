//! The tools the AI is given, over MCP on stdio: the member's account to read,
//! and suggestions. A suggestion does nothing here. It goes to the member's
//! device, which does it only when they say so.

use std::io::{BufRead, Write};

use serde_json::{json, Value};

use crate::config;

pub const PROPOSALS_ENV: &str = "GD_COMPUTER_PROPOSALS";
const MAX_PROPOSALS: usize = 10;

struct Propose {
    name: &'static str,
    about: &'static str,
    args: &'static str,
    needs: &'static [&'static str],
}

const PROPOSE: &[Propose] = &[
    Propose { name: "propose_study", needs: &["study"],
        about: "Suggest adding an indicator to the chart. Use a name from the indicators listed with the chart.",
        args: r#"{"study":{"type":"string"}}"# },
    Propose { name: "propose_chart", needs: &["symbol", "timeframe"],
        about: "Suggest showing another market or timeframe.",
        args: r#"{"symbol":{"type":"string"},"timeframe":{"enum":["M1","M5","M15","M30","H1","H4","D1"]}}"# },
    Propose { name: "propose_drawing", needs: &["symbol", "kind", "price"],
        about: "Suggest drawing a level, a zone (two prices) or a trend line (two prices and times, in unix seconds) on the chart.",
        args: r#"{"symbol":{"type":"string"},"kind":{"enum":["level","zone","trend"]},"price":{"type":"number"},"price2":{"type":"number"},"time":{"type":"integer"},"time2":{"type":"integer"},"label":{"type":"string"}}"# },
    Propose { name: "propose_alert", needs: &["symbol", "price"],
        about: "Suggest a price alert.",
        args: r#"{"symbol":{"type":"string"},"price":{"type":"number"},"note":{"type":"string"}}"# },
    Propose { name: "propose_order", needs: &["symbol", "side", "entry", "stop", "target"],
        about: "Suggest a trade. It fills in the order ticket for the member to check; it never places an order.",
        args: r#"{"symbol":{"type":"string"},"side":{"enum":["buy","sell"]},"entry":{"type":"number"},"stop":{"type":"number"},"target":{"type":"number"},"note":{"type":"string"}}"# },
    Propose { name: "propose_pine_script", needs: &["title", "source"],
        about: "Suggest a Pine Script v5/v6 chart indicator or strategy. The member taps Add to chart on their device to draw and save it.",
        args: r#"{"title":{"type":"string"},"source":{"type":"string"},"overlay":{"type":"boolean"}}"# },
];

fn described(p: &Propose) -> Value {
    let properties: Value = serde_json::from_str(p.args).unwrap_or_else(|_| json!({}));
    json!({"name": p.name, "description": p.about,
        "inputSchema": {"type": "object", "properties": properties, "required": p.needs, "additionalProperties": false},
        "annotations": {"readOnlyHint": true, "destructiveHint": false, "openWorldHint": false}})
}

/// The same rules as the schema, which a model may ignore. The device checks again.
pub fn check(name: &str, args: &Value) -> Result<(), String> {
    let p = PROPOSE
        .iter()
        .find(|p| p.name == name)
        .ok_or("unknown tool")?;
    let schema: Value = serde_json::from_str(p.args).unwrap_or_default();
    let given = args.as_object().ok_or("arguments must be an object")?;
    for (k, v) in given {
        let s = &schema[k];
        let ok = if let Some(allowed) = s["enum"].as_array() {
            allowed.contains(v)
        } else {
            match s["type"].as_str() {
                Some("string") => {
                    let cap = if name == "propose_pine_script" && k == "source" {
                        24_000
                    } else {
                        300
                    };
                    v.as_str()
                        .is_some_and(|t| !t.trim().is_empty() && t.len() <= cap)
                }
                Some("boolean") => v.is_boolean(),
                Some("number") => v.is_number(),
                Some("integer") => v.is_i64(),
                _ => return Err(format!("unknown argument {k}")),
            }
        };
        if !ok {
            return Err(format!("{k} is not valid"));
        }
    }
    if let Some(k) = p.needs.iter().find(|k| !given.contains_key(**k)) {
        return Err(format!("{k} is needed"));
    }
    let n = |k: &str| args[k].as_f64();
    match name {
        "propose_drawing" if args["kind"] == "zone" && n("price2").is_none() => {
            return Err("a zone needs price2".into())
        }
        "propose_drawing"
            if args["kind"] == "trend"
                && (n("price2").is_none() || args["time"].is_null() || args["time2"].is_null()) =>
        {
            return Err("a trend line needs price2, time and time2".into())
        }
        "propose_order" => {
            let (e, s, t) = (
                n("entry").unwrap_or(0.0),
                n("stop").unwrap_or(0.0),
                n("target").unwrap_or(0.0),
            );
            let sides = if args["side"] == "buy" {
                s < e && e < t
            } else {
                t < e && e < s
            };
            if !sides || e.min(s).min(t) <= 0.0 {
                return Err("the stop must be on the losing side of the entry and the target on the winning side".into());
            }
        }
        _ => {}
    }
    Ok(())
}

pub struct Bridge {
    http: reqwest::Client,
    config: Option<config::Config>,
    readable: Option<Vec<Value>>,
    proposed: usize,
}

impl Bridge {
    pub fn new(config: Option<config::Config>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .user_agent("Mozilla/5.0")
            .build()
            .unwrap_or_default();
        Self {
            http,
            config,
            readable: None,
            proposed: 0,
        }
    }

    async fn hub(&self, method: &str, params: Value) -> Result<Value, String> {
        let c = self.config.as_ref().ok_or("not paired")?;
        let r = self
            .http
            .post(format!("{}/v1/mcp", c.hub))
            .bearer_auth(&c.token)
            .header("accept", "application/json, text/event-stream")
            .json(&json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}))
            .send()
            .await
            .map_err(|_| "the account could not be reached")?;
        let v: Value = r
            .json()
            .await
            .map_err(|_| "the account could not be read")?;
        match v["error"]["message"].as_str() {
            Some(e) => Err(e.to_string()),
            None => Ok(v["result"].clone()),
        }
    }

    /// Only what the hub marks as reading. This computer's token cannot change anything either.
    async fn readable(&mut self) -> &[Value] {
        if self.readable.is_none() {
            if let Ok(v) = self.hub("tools/list", json!({})).await {
                self.readable = Some(
                    v["tools"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|t| t["annotations"]["readOnlyHint"] == true)
                        .cloned()
                        .collect(),
                );
            }
        }
        self.readable.as_deref().unwrap_or(&[])
    }

    async fn call(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        if PROPOSE.iter().any(|p| p.name == name) {
            check(name, args)?;
            if self.proposed >= MAX_PROPOSALS {
                return Err("that is enough suggestions for one answer".into());
            }
            let path = std::env::var_os(PROPOSALS_ENV).ok_or("suggestions are not available")?;
            let line = json!({"id": uuid::Uuid::new_v4().to_string(), "name": name, "args": args})
                .to_string();
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .and_then(|mut f| writeln!(f, "{line}"))
                .map_err(|e| e.to_string())?;
            self.proposed += 1;
            return Ok(
                json!({"content": [{"type": "text", "text": "Suggested. Nothing has changed: the member decides on their device."}]}),
            );
        }
        if !self.readable().await.iter().any(|t| t["name"] == name) {
            return Err("unknown tool".into());
        }
        self.hub("tools/call", json!({"name": name, "arguments": args}))
            .await
    }

    /// The answer to one MCP message; a notification has none.
    pub async fn answer(&mut self, req: &Value) -> Option<Value> {
        let id = req.get("id")?.clone();
        let result = match req["method"].as_str().unwrap_or_default() {
            "initialize" => json!({
                "protocolVersion": req["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": {"tools": {}}, "serverInfo": {"name": "trading", "version": env!("CARGO_PKG_VERSION")},
            }),
            "ping" => json!({}),
            "tools/list" => {
                let mut tools: Vec<Value> = PROPOSE.iter().map(described).collect();
                tools.extend(self.readable().await.iter().cloned());
                json!({"tools": tools})
            }
            "tools/call" => {
                let empty = json!({});
                let args = req["params"].get("arguments").unwrap_or(&empty);
                match self
                    .call(req["params"]["name"].as_str().unwrap_or_default(), args)
                    .await
                {
                    Ok(v) => v,
                    Err(e) => json!({"isError": true, "content": [{"type": "text", "text": e}]}),
                }
            }
            _ => {
                return Some(
                    json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "unknown method"}}),
                )
            }
        };
        Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
    }
}

pub async fn serve() {
    let mut bridge = Bridge::new(config::load(&config::home()));
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(req) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if let Some(a) = bridge.answer(&req).await {
            let mut out = std::io::stdout().lock();
            if writeln!(out, "{a}").and_then(|_| out.flush()).is_err() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestions_are_checked() {
        let order = |side: &str, e: f64, s: f64, t: f64| json!({"symbol": "XAUUSD", "side": side, "entry": e, "stop": s, "target": t});
        assert!(check("propose_order", &order("buy", 10.0, 9.0, 12.0)).is_ok());
        assert!(check("propose_order", &order("sell", 10.0, 11.0, 8.0)).is_ok());
        assert!(check("propose_order", &order("buy", 10.0, 11.0, 12.0)).is_err());
        assert!(
            check(
                "propose_order",
                &json!({"symbol": "XAUUSD", "side": "buy", "entry": 10, "stop": 9})
            )
            .is_err(),
            "every trade has a target"
        );
        assert!(check("propose_drawing", &json!({"kind": "zone", "price": 1})).is_err());
        assert!(check(
            "propose_alert",
            &json!({"symbol": "XAUUSD", "price": 1, "shell": "x"})
        )
        .is_err());
        assert!(check(
            "propose_chart",
            &json!({"symbol": "XAUUSD", "timeframe": "M2"})
        )
        .is_err());
        assert!(check("place_order", &json!({})).is_err());
    }

    #[tokio::test]
    async fn unpaired_it_still_lists_suggestions_and_nothing_that_acts() {
        let mut b = Bridge::new(None);
        let l = b
            .answer(&json!({"id": 1, "method": "tools/list"}))
            .await
            .unwrap();
        let names: Vec<&str> = l["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert!(names.len() == PROPOSE.len() && names.iter().all(|n| n.starts_with("propose_")));
        let r = b.answer(&json!({"id": 2, "method": "tools/call", "params": {"name": "update_settings", "arguments": {}}})).await.unwrap();
        assert_eq!(r["result"]["isError"], true);
        assert!(b
            .answer(&json!({"method": "notifications/initialized"}))
            .await
            .is_none());
    }
}
