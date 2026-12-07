//! Lets a member's phone, tablet and other computers use the AI tool that is
//! installed and signed in here. It calls out to the hub; nothing listens on
//! this computer.

mod autostart;
mod bridge;
mod claude;
mod config;
mod providers;
mod threads;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::{self, client::IntoClientRequest, Message};

use config::Config;

const HELP: &str = "Use the AI on this computer from your other devices.

  gd-computer setup --hub https://your-website   pair it, start it now and at every sign-in
  gd-computer pair --hub https://your-website [--name \"Study PC\"]
  gd-computer run       stay connected
  gd-computer status    is it paired, and is the AI ready
  gd-computer unpair    forget the pairing and stop starting (also remove it on your account)";

fn option(args: &[String], k: &str) -> Option<String> {
    args.iter()
        .position(|a| a == k)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

async fn pair(home: &Path, args: &[String]) -> Result<(), String> {
    let hub =
        config::hub_address(&option(args, "--hub").ok_or("say which website: --hub https://…")?)?;
    let name = option(args, "--name")
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .unwrap_or_else(|| "Computer".into());
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .user_agent("Mozilla/5.0")
        .build()
        .map_err(|e| e.to_string())?;
    let post = |path: &'static str, body: Value| {
        let req = http.post(format!("{hub}{path}")).json(&body);
        async move {
            let r = req
                .send()
                .await
                .map_err(|_| "the website could not be reached".to_string())?;
            if !r.status().is_success() {
                return Err(format!("the website answered {}", r.status()));
            }
            r.json::<Value>()
                .await
                .map_err(|_| "the website's answer could not be read".to_string())
        }
    };
    let made = post(
        "/v1/computers/pair",
        json!({"name": name, "os": std::env::consts::OS}),
    )
    .await?;
    let (code, secret) = (
        made["code"].as_str().unwrap_or_default(),
        made["secret"].as_str().unwrap_or_default(),
    );
    if code.len() != 8 || secret.is_empty() {
        return Err("the website's answer could not be read".into());
    }
    println!("On your phone or the website, open Computers, choose Add a computer and enter:\n\n    {}-{}\n\nWaiting (10 minutes)…", &code[..4], &code[4..]);
    loop {
        tokio::time::sleep(Duration::from_secs(3)).await;
        // One failed check is not the end of the wait.
        let Ok(v) = post("/v1/computers/pair/poll", json!({"secret": secret})).await else {
            continue;
        };
        match v["status"].as_str() {
            Some("paired") => {
                let token = v["token"].as_str().unwrap_or_default().to_string();
                config::save(home, &Config { hub, token, name }).map_err(|e| e.to_string())?;
                println!("Paired.");
                return Ok(());
            }
            Some("waiting") => {}
            _ => return Err("the code ran out; run it again for a new one".into()),
        }
    }
}

/// Left behind when the account no longer knows this computer, so setup pairs it again.
const REMOVED: &str = "removed";

enum End {
    /// The pairing was removed or has expired.
    Removed,
    Lost(String),
}

async fn session(c: &Config, desk: &Arc<threads::Desk>) -> End {
    let lost = |e: &dyn std::fmt::Display| End::Lost(e.to_string());
    let url = format!("{}/v1/computer/ws", c.hub.replacen("http", "ws", 1));
    let mut req = match url.into_client_request() {
        Ok(r) => r,
        Err(e) => return lost(&e),
    };
    match format!("Bearer {}", c.token).parse() {
        Ok(v) => {
            req.headers_mut().insert("authorization", v);
        }
        Err(_) => return End::Removed,
    }
    let ws = match tokio::time::timeout(
        Duration::from_secs(30),
        tokio_tungstenite::connect_async(req),
    )
    .await
    {
        Err(_) => return End::Lost("no answer".into()),
        Ok(Ok((ws, _))) => ws,
        Ok(Err(tungstenite::Error::Http(r))) if matches!(r.status().as_u16(), 401 | 403) => {
            return End::Removed
        }
        Ok(Err(e)) => return lost(&e),
    };
    let (mut tx, mut rx) = ws.split();
    let tools = providers::all_tools().await;
    let hello = json!({"type": "hello", "version": env!("CARGO_PKG_VERSION"), "tools": tools});
    if let Err(e) = tx.send(Message::Text(hello.to_string())).await {
        return lost(&e);
    }
    println!("Connected.");
    let (out, mut answers) = tokio::sync::mpsc::channel::<String>(64);
    let mut look = tokio::time::interval(Duration::from_secs(30));
    look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // One check at a time, beside the conversation rather than in its way.
    let mut check: Option<tokio::task::JoinHandle<Vec<Value>>> = None;
    let any_ready = tools.iter().any(|t| t["state"] == "ready");
    loop {
        tokio::select! {
            // Signed in since: connecting again tells the other devices.
            _ = look.tick(), if !any_ready => {
                if check.as_ref().is_some_and(|c| !c.is_finished()) { continue }
                if let Some(c) = check.take() {
                    if c.await.is_ok_and(|now| now != tools) { return End::Lost("the AI's state changed".into()) }
                }
                check = Some(tokio::spawn(providers::all_tools()));
            }
            Some(a) = answers.recv() => if let Err(e) = tx.send(Message::Text(a)).await { return lost(&e) },
            m = tokio::time::timeout(Duration::from_secs(80), rx.next()) => match m {
                Err(_) => return End::Lost("nothing heard".into()),
                Ok(None) => return End::Lost("closed".into()),
                Ok(Some(Err(e))) => return lost(&e),
                Ok(Some(Ok(Message::Text(t)))) => {
                    let (desk, out) = (desk.clone(), out.clone());
                    tokio::spawn(async move {
                        let Ok(v) = serde_json::from_str::<Value>(&t) else { return };
                        let a = match desk.answer(v["op"].as_str().unwrap_or_default(), &v["args"]).await {
                            Ok(ok) => json!({"id": v["id"], "ok": ok}),
                            Err(e) => json!({"id": v["id"], "error": e}),
                        };
                        let _ = out.send(a.to_string()).await;
                    });
                }
                Ok(Some(Ok(_))) => { let _ = tx.flush().await; }
            },
        }
    }
}

async fn run(home: &Path) -> Result<(), String> {
    let c = config::load(home).ok_or("this computer is not paired yet")?;
    // A second copy would fight the first for the connection.
    let lock = std::fs::File::create(home.join("running.lock")).map_err(|e| e.to_string())?;
    if lock.try_lock().is_err() {
        return Err("it is already running on this computer".into());
    }
    let desk = threads::Desk::open(home, None);
    let mut wait = 2;
    loop {
        let began = std::time::Instant::now();
        match session(&c, &desk).await {
            // Not a failure, or the system would start it again for ever.
            End::Removed => {
                let _ = config::write(&home.join(REMOVED), "");
                println!("This computer was removed from the account. Run setup again to pair it.");
                return Ok(());
            }
            End::Lost(why) => println!("Not connected ({why}). Trying again."),
        }
        wait = if began.elapsed() > Duration::from_secs(60) {
            2
        } else {
            (wait * 2).min(60)
        };
        tokio::time::sleep(Duration::from_secs(wait)).await;
    }
}

async fn setup(home: &Path, args: &[String]) -> Result<(), String> {
    let hub =
        config::hub_address(&option(args, "--hub").ok_or("say which website: --hub https://…")?)?;
    let paired = config::load(home).filter(|_| !home.join(REMOVED).exists());
    if paired.as_ref().is_some_and(|c| c.hub != hub) {
        return Err(
            "this computer is paired with another website; run gd-computer unpair first".into(),
        );
    }
    if paired.is_none() {
        pair(home, args).await?;
        let _ = std::fs::remove_file(home.join(REMOVED));
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    autostart::on(&exe).map_err(|e| format!("paired, but it could not be set to start by itself: {e}. Start it with: gd-computer run"))?;
    println!("It is running, and starts by itself when you sign in to this computer. You can close this window.");
    if claude::status().await["state"] != "ready" {
        println!(
            "Install Claude Code and sign in to it here. Your devices will see it within a minute."
        );
    }
    Ok(())
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let home = config::home();
    let done = match args.first().map(String::as_str) {
        Some("pair") => pair(&home, &args).await,
        Some("setup") => setup(&home, &args).await,
        Some("run") => run(&home).await,
        Some("mcp") => {
            bridge::serve().await;
            Ok(())
        }
        Some("status") => {
            let paired = config::load(&home);
            println!(
                "{}",
                paired.map_or("Not paired.".into(), |c| format!(
                    "Paired with {} as {}.",
                    c.hub, c.name
                ))
            );
            println!(
                "Claude Code: {}",
                claude::status().await["state"]
                    .as_str()
                    .unwrap_or("unknown")
            );
            Ok(())
        }
        Some("unpair") => {
            let _ = autostart::off();
            config::forget(&home).map_err(|_| "this computer is not paired".into())
        }
        _ => {
            println!("{HELP}");
            Ok(())
        }
    };
    if let Err(e) = done {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
