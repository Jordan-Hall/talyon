//! gd-hub command line.
//!
//!   gd-hub init          [--config FILE]   make keys and the ingest token (prints paths, never values)
//!   gd-hub create-tenant [--config FILE] --id tmt --name "Partner Brand" [--accent #D9A441]
//!   gd-hub create-user   [--config FILE] --email E [--name N] [--tenant ID] [--role KEY]
//!                        default: an owner of Talyon, the platform tenant (a platform owner);
//!                        password from GD_HUB_USER_PASSWORD or one line on stdin; never echoed
//!   gd-hub copy-connection [--config FILE] --to ID [--from ID]
//!                        give a brand its own copy of the broker connection settings of
//!                        another (the platform by default); keeps any it already has
//!   gd-hub reset-2fa     [--config FILE] --email E [--tenant ID]
//!                        turn off a user's two-step sign-in and end their sessions (a lost
//!                        phone); the only way for a platform owner
//!   gd-hub require-password-change [--config FILE] --email E [--tenant ID]
//!                        make a user choose their own password at their next sign-in
//!                        (someone still on a one-time password from before the hub asked)
//!   gd-hub retire-strategy-channels [--config FILE]
//!                        delete the old "Talyon BTC/Gold Strategy" channels and everything
//!                        posted on them; safe to run again (finds nothing the second time)
//!   gd-hub remove-channels [--config FILE] --ids ID,ID,...
//!                        remove channels the platform no longer carries, as "Remove channel"
//!                        in the admin does: listed nowhere, sent to no one, history kept, not
//!                        brought back by posting again; safe to run again
//!   gd-hub name-topics   [--config FILE] --channel ID [--file TOPICS.json]
//!                        a forum group's topics as channels of their own, by their titles
//!                        ([{"id": 19, "title": "ONYX"}, ...], from the file or stdin): added
//!                        off where new, named where still "Topic N"; safe to run again
//!   gd-hub mail-check    [--config FILE] [--provider smtp|ses]
//!                        smtp: connect, EHLO, log in, quit; ses: ask SES about the
//!                        account. Sends nothing. --provider overrides [mail] provider
//!   gd-hub mail-test     [--config FILE] --to ADDRESS [--provider smtp]
//!                        send one test message through the SMTP server
//!   gd-hub vapid-keygen  [--config FILE]   make the Web Push key; prints only its public half
//!   gd-hub serve         [--config FILE]   run the hub (loopback only unless configured)
//!   gd-hub migrate-to-surreal [--config FILE] [--from hub.db] [--dry-run | --into URL] [--verify-only] [--samples N]
//!                        copy the SQLite store into SurrealDB, then compare the two and print
//!                        the report (tables, counts, digests; never values). The source is read
//!                        from a snapshot and never written. --dry-run copies into an in-memory
//!                        SurrealDB instead of [database]; --into names any other target
//!                        (mem://, surrealkv://DIR). Exit status 2 when they differ.
//!   gd-hub copy-back-from-surreal [--config FILE] --to NEW.db [--from-url URL]
//!                        the way back from mode = "surreal": every SurrealDB record into a new
//!                        SQLite file (refuses an existing file), then compared like the copy.
//!   gd-hub surreal-preflight [--config FILE] [--into URL]
//!                        try what the store needs on the [database] SurrealDB (scratch table
//!                        gd_preflight, removed after): defining rules, refusals, transactions,
//!                        round-trip times. Exit status 2 when a check fails.

use std::io::Write;
use std::path::PathBuf;

use talyon_hub::config::Config;
use talyon_hub::{auth, db, store};

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn main() {
    // One TLS provider for the whole process, before anything connects (Cargo.toml says why).
    let _ = rustls::crypto::ring::default_provider().install_default();
    // Logs on stderr, so a command's report on stdout stays clean.
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("GD_HUB_LOG")
                .unwrap_or_else(|_| "info".into()),
        )
        .with_writer(std::io::stderr)
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let config_path = arg(&args, "--config")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("GD_HUB_CONFIG").map(PathBuf::from));
    let cfg = match Config::load(config_path.as_deref()) {
        Ok(c) => c,
        Err(e) => fail(&e),
    };
    let result = match args.first().map(String::as_str) {
        Some("init") => init(&cfg),
        Some("create-tenant") => create_tenant(&cfg, &args),
        Some("set-logo") => set_logo(&cfg, &args),
        Some("create-user") => create_user(&cfg, &args),
        Some("copy-connection") => copy_connection(&cfg, &args),
        Some("reset-2fa") => reset_two_factor(&cfg, &args),
        Some("require-password-change") => require_password_change(&cfg, &args),
        Some("retire-strategy-channels") => retire_strategy_channels(&cfg),
        Some("remove-channels") => remove_channels(&cfg, &args),
        Some("name-topics") => name_topics(&cfg, &args),
        Some("mail-check") => mail_check(&cfg, &args),
        Some("mail-test") => mail_test(&cfg, &args),
        Some("vapid-keygen") => vapid_keygen(&cfg),
        Some("seed-marketplace") => seed_marketplace(&cfg),
        Some("account-config") => account_config_cmd(&cfg, &args[1..]),
        Some("serve") => serve(cfg),
        Some("migrate-to-surreal") => migrate_to_surreal(&cfg, &args),
        Some("surreal-preflight") => surreal_preflight(&cfg, &args),
        Some("copy-back-from-surreal") => copy_back_from_surreal(&cfg, &args),
        _ => Err("usage: talyon-hub init | create-tenant --id ID --name N [--accent #rrggbb] | set-logo --tenant ID --file F | create-user --email E [--name N] [--tenant ID] [--role KEY] | copy-connection --to ID [--from ID] | reset-2fa --email E [--tenant ID] | require-password-change --email E [--tenant ID] | retire-strategy-channels | remove-channels --ids ID,ID | name-topics --channel ID [--file F] | mail-check [--provider smtp|ses] | mail-test --to ADDRESS [--provider smtp] | vapid-keygen | migrate-to-surreal [--from F] [--dry-run | --into URL] [--verify-only] [--samples N] | surreal-preflight [--into URL] | serve   [--config FILE]".into()),
    };
    if let Err(e) = result {
        fail(&e);
    }
}

fn fail(msg: &str) -> ! {
    eprintln!("talyon-hub: {msg}");
    std::process::exit(1)
}

fn init(cfg: &Config) -> Result<(), String> {
    std::fs::create_dir_all(&cfg.secrets_dir).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&cfg.data_dir).map_err(|e| e.to_string())?;
    auth::load_or_create_key(&cfg.secret(talyon_hub::TOKEN_KEY)).map_err(|e| e.to_string())?;
    auth::load_or_create_key(&cfg.secret(talyon_hub::PROFILE_KEY)).map_err(|e| e.to_string())?;
    let ingest = cfg.secret(talyon_hub::INGEST_TOKEN);
    if !ingest.exists() {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&ingest)
            .map_err(|e| e.to_string())?;
        f.write_all(auth::random_token(32).as_bytes())
            .map_err(|e| e.to_string())?;
    }
    db::open_configured(&cfg.database, &cfg.data_dir)?;
    println!(
        "secrets in {} (token.key, profile.key, ingest.token)",
        cfg.secrets_dir.display()
    );
    println!("database at {}", cfg.data_dir.join("hub.db").display());
    println!(
        "give the watcher the ingest token by file: --hub-token-file {}",
        ingest.display()
    );
    Ok(())
}

fn open_db(cfg: &Config) -> Result<talyon_hub::storage::Connection, String> {
    std::fs::create_dir_all(&cfg.data_dir).map_err(|e| e.to_string())?;
    db::open_configured(&cfg.database, &cfg.data_dir)
}

fn create_tenant(cfg: &Config, args: &[String]) -> Result<(), String> {
    let id = arg(args, "--id")
        .filter(|i| store::valid_tenant_id(i))
        .ok_or("--id must be 2-40 lowercase letters or digits")?;
    let name = arg(args, "--name").ok_or("--name is required")?;
    let accent = arg(args, "--accent").unwrap_or_else(|| "#D9A441".into());
    if !store::valid_accent(&accent) {
        return Err("--accent must be #rrggbb".into());
    }
    let c = open_db(cfg)?;
    store::create_tenant(&c, &id, name.trim(), &accent)
        .map_err(|e| format!("could not create tenant: {e}"))?;
    let platform = store::platform_tenant(&c).map_err(|e| e.to_string())?.id;
    store::audit(
        &c,
        &platform,
        None,
        "tenant.create",
        &format!("tenant:{id}"),
        serde_json::json!({"name": name, "by": "cli"}),
    )
    .map_err(|e| e.to_string())?;
    println!("tenant {id} created");
    Ok(())
}

/// The brand's logo from a file, as its staff would upload it.
fn set_logo(cfg: &Config, args: &[String]) -> Result<(), String> {
    let id = arg(args, "--tenant").ok_or("--tenant is required")?;
    let file = arg(args, "--file").ok_or("--file is required")?;
    let bytes = std::fs::read(&file).map_err(|e| format!("{file}: {e}"))?;
    let kind = talyon_hub::snapshot::logo_type(&bytes)?;
    let c = open_db(cfg)?;
    store::tenant(&c, &id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("no tenant {id}"))?;
    store::set_logo(&c, &id, kind, &bytes).map_err(|e| e.to_string())?;
    store::audit(
        &c,
        &id,
        None,
        "branding.logo",
        &format!("tenant:{id}"),
        serde_json::json!({"bytes": bytes.len(), "type": kind, "by": "cli"}),
    )
    .map_err(|e| e.to_string())?;
    println!("{id}: logo set ({kind}, {} bytes)", bytes.len());
    Ok(())
}

/// A brand uses only its own broker connection settings; this starts it off
/// with a copy of another brand's.
fn copy_connection(cfg: &Config, args: &[String]) -> Result<(), String> {
    let to = arg(args, "--to").ok_or("--to is required")?;
    let key = auth::load_or_create_key(&cfg.secret(talyon_hub::PROFILE_KEY))
        .map_err(|e| e.to_string())?;
    let c = open_db(cfg)?;
    let from = match arg(args, "--from") {
        Some(f) => f,
        None => store::platform_tenant(&c).map_err(|e| e.to_string())?.id,
    };
    for id in [&from, &to] {
        store::tenant(&c, id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("no tenant {id}"))?;
    }
    let copied = talyon_hub::profiles::copy(&c, &key, &from, &to)?;
    println!("{to}: copied {} from {from} {copied:?}", copied.len());
    Ok(())
}

/// A user of a tenant; by default an owner of the platform tenant.
fn create_user(cfg: &Config, args: &[String]) -> Result<(), String> {
    let email = arg(args, "--email")
        .and_then(|e| store::normalise_email(&e))
        .ok_or("--email is required")?;
    let name = arg(args, "--name").unwrap_or_default();
    let tenant = arg(args, "--tenant").unwrap_or_else(|| db::PLATFORM_TENANT.to_string());
    let role = arg(args, "--role").unwrap_or_else(|| talyon_hub::caps::OWNER.to_string());
    let password = match std::env::var("GD_HUB_USER_PASSWORD") {
        Ok(p) => p,
        Err(_) => {
            eprintln!("password (one line on stdin; not echoed by this program):");
            let mut line = String::new();
            std::io::stdin()
                .read_line(&mut line)
                .map_err(|e| e.to_string())?;
            line.trim_end_matches(['\r', '\n']).to_string()
        }
    };
    auth::check_password_rules(&password)?;
    let hash = auth::hash_password(&password)?;
    let c = open_db(cfg)?;
    if store::tenant(&c, &tenant)
        .map_err(|e| e.to_string())?
        .is_none()
    {
        return Err(format!(
            "no tenant {tenant}; make it with create-tenant first"
        ));
    }
    if store::role_by_key(&c, &tenant, &role)
        .map_err(|e| e.to_string())?
        .is_none()
    {
        return Err(format!("{tenant} has no role {role}"));
    }
    let id = store::create_user(&c, &tenant, &email, &name, &hash, &role)
        .map_err(|e| format!("could not create the user: {e}"))?;
    store::audit(
        &c,
        &tenant,
        None,
        "user.create",
        &format!("user:{id}"),
        serde_json::json!({"email": email, "role": role, "by": "cli"}),
    )
    .map_err(|e| e.to_string())?;
    println!("{role} {email} created in {tenant} (user {id})");
    Ok(())
}

fn reset_two_factor(cfg: &Config, args: &[String]) -> Result<(), String> {
    let email = arg(args, "--email")
        .and_then(|e| store::normalise_email(&e))
        .ok_or("--email is required")?;
    let tenant = arg(args, "--tenant").unwrap_or_else(|| db::PLATFORM_TENANT.to_string());
    let c = open_db(cfg)?;
    let user = store::user_by_email(&c, &tenant, &email)
        .map_err(|e| e.to_string())?
        .ok_or(format!("no login {email} at {tenant}"))?;
    store::clear_two_factor(&c, user.id).map_err(|e| e.to_string())?;
    store::revoke_sessions_except(&c, user.id, None).map_err(|e| e.to_string())?;
    store::audit(
        &c,
        &tenant,
        None,
        "user.2fa_reset",
        &format!("user:{}", user.id),
        serde_json::json!({"by": "cli"}),
    )
    .map_err(|e| e.to_string())?;
    println!("two-step sign-in is off for {email} at {tenant}; every session ended");
    Ok(())
}

fn require_password_change(cfg: &Config, args: &[String]) -> Result<(), String> {
    let email = arg(args, "--email")
        .and_then(|e| store::normalise_email(&e))
        .ok_or("--email is required")?;
    let tenant = arg(args, "--tenant").unwrap_or_else(|| db::PLATFORM_TENANT.to_string());
    let c = open_db(cfg)?;
    let user = store::user_by_email(&c, &tenant, &email)
        .map_err(|e| e.to_string())?
        .ok_or(format!("no login {email} at {tenant}"))?;
    store::require_password_change(&c, user.id).map_err(|e| e.to_string())?;
    store::audit(
        &c,
        &tenant,
        None,
        "user.password_change_required",
        &format!("user:{}", user.id),
        serde_json::json!({"by": "cli"}),
    )
    .map_err(|e| e.to_string())?;
    println!("{email} at {tenant} chooses a new password at their next sign-in");
    Ok(())
}

fn retire_strategy_channels(cfg: &Config) -> Result<(), String> {
    let c = open_db(cfg)?;
    for id in talyon_hub::ops::RETIRED_CHANNELS {
        let (channels, posts) = store::retire_channel(&c, id).map_err(|e| e.to_string())?;
        if channels + posts > 0 {
            store::audit(
                &c,
                db::PLATFORM_TENANT,
                None,
                "channel.retired",
                &format!("channel:{id}"),
                serde_json::json!({"by": "cli", "posts": posts}),
            )
            .map_err(|e| e.to_string())?;
        }
        println!("channel {id}: {channels} channel row(s), {posts} post(s) deleted");
    }
    Ok(())
}

fn remove_channels(cfg: &Config, args: &[String]) -> Result<(), String> {
    let ids = arg(args, "--ids").ok_or("--ids is required: comma-separated channel ids")?;
    let ids: Vec<i64> = ids
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.parse::<i64>()
                .map_err(|_| format!("not a channel id: {s}"))
        })
        .collect::<Result<_, _>>()?;
    if ids.is_empty() {
        return Err("--ids names no channel".into());
    }
    let c = open_db(cfg)?;
    for id in ids {
        let Some(ch) = store::channel(&c, id).map_err(|e| e.to_string())? else {
            println!("channel {id}: not on the hub");
            continue;
        };
        if store::remove_channel(&c, id).map_err(|e| e.to_string())? {
            store::audit(
                &c,
                db::PLATFORM_TENANT,
                None,
                "channel.removed",
                &format!("channel:{id}"),
                serde_json::json!({"by": "cli", "name": ch.name}),
            )
            .map_err(|e| e.to_string())?;
            println!("channel {id} ({}): removed", ch.name);
        } else {
            println!("channel {id} ({}): already removed", ch.name);
        }
    }
    Ok(())
}

fn name_topics(cfg: &Config, args: &[String]) -> Result<(), String> {
    use talyon_core::signals::topics;
    let group: i64 = arg(args, "--channel")
        .ok_or("--channel is required: the forum group's id")?
        .parse()
        .map_err(|_| "--channel must be a channel id")?;
    let text = match arg(args, "--file") {
        Some(f) => std::fs::read_to_string(&f).map_err(|e| format!("{f}: {e}"))?,
        None => std::io::read_to_string(std::io::stdin()).map_err(|e| e.to_string())?,
    };
    let list: Vec<serde_json::Value> =
        serde_json::from_str(&text).map_err(|e| format!("topics: {e}"))?;
    let c = open_db(cfg)?;
    let ch = store::channel(&c, group)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("channel {group} is not on the hub"))?;
    for t in list {
        let (Some(id), Some(title)) = (
            t.get("id").and_then(serde_json::Value::as_i64),
            t.get("title").and_then(serde_json::Value::as_str),
        ) else {
            continue;
        };
        let key = topics::channel_key(group, Some(id));
        if key == group {
            println!("topic {id} ({title}): the group's own row");
            continue;
        }
        store::note_topic_channel(&c, key, Some(title), &ch.name).map_err(|e| e.to_string())?;
        let now = store::channel(&c, key)
            .map_err(|e| e.to_string())?
            .map(|c| (c.name, c.enabled))
            .unwrap_or_default();
        println!(
            "topic {id}: channel {key} \"{}\" ({})",
            now.0,
            if now.1 { "on" } else { "off" }
        );
    }
    Ok(())
}

/// The provider to check or test: --provider, else the configured one. Lets
/// SMTP be proven while the hub still sends through SES.
fn mail_provider(
    cfg: &Config,
    args: &[String],
) -> Result<(talyon_hub::config::MailConfig, String), String> {
    let m = cfg.mail.clone().ok_or("no [mail] in the config")?;
    let provider = arg(args, "--provider").unwrap_or_else(|| m.provider.clone());
    Ok((m, provider))
}

fn mail_check(cfg: &Config, args: &[String]) -> Result<(), String> {
    let (m, provider) = mail_provider(cfg, args)?;
    let rt = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
    match provider.as_str() {
        "smtp" => {
            let smtp = talyon_hub::mail::Smtp::new(talyon_hub::mail::smtp_settings(cfg, &m)?)?;
            println!("{}", rt.block_on(smtp.check())?);
            Ok(())
        }
        "ses" => ses_check(cfg, &m, &rt),
        other => Err(format!("mail-check knows smtp and ses, not {other}")),
    }
}

/// Sends one message, to prove delivery end to end (headers, SPF, DKIM,
/// DMARC at the receiver).
fn mail_test(cfg: &Config, args: &[String]) -> Result<(), String> {
    use talyon_hub::mail::Mailer;
    let (m, provider) = mail_provider(cfg, args)?;
    let to = arg(args, "--to").ok_or("--to is required")?;
    if provider != "smtp" {
        return Err("mail-test sends through smtp only; use --provider smtp".into());
    }
    let smtp = talyon_hub::mail::Smtp::new(talyon_hub::mail::smtp_settings(cfg, &m)?)?;
    let rt = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
    let when = jiff::Timestamp::now();
    rt.block_on(smtp.send(
        &to,
        "Mail server test",
        &format!("A test from gd-hub at {when}.\n\nOpen \"Show original\" (Gmail) or \"View message source\" (Outlook) and check that SPF, DKIM and DMARC all say pass.\n"),
    ))?;
    println!(
        "handed to {}:{}; check the inbox of {to}",
        m.smtp_host, m.smtp_port
    );
    Ok(())
}

fn ses_check(
    cfg: &Config,
    m: &talyon_hub::config::MailConfig,
    rt: &tokio::runtime::Runtime,
) -> Result<(), String> {
    let text = std::fs::read_to_string(cfg.secret(&m.ses_key_file))
        .map_err(|_| format!("{} is missing", cfg.secret(&m.ses_key_file).display()))?;
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let (Some(id), Some(secret)) = (lines.next(), lines.next()) else {
        return Err("the key file needs two lines".into());
    };
    let ses = talyon_hub::mail::Ses::new(
        id.into(),
        secret.into(),
        m.ses_region.clone(),
        m.from.clone(),
    );
    println!("{}", rt.block_on(ses.check())?);
    Ok(())
}

fn vapid_keygen(cfg: &Config) -> Result<(), String> {
    let file = cfg
        .webpush
        .as_ref()
        .map(|w| w.vapid_key_file.clone())
        .unwrap_or_else(|| "vapid-private.pem".into());
    let path = cfg.secret(&file);
    std::fs::create_dir_all(&cfg.secrets_dir).map_err(|e| e.to_string())?;
    let (pem, public) = talyon_hub::push::webpush::generate_vapid();
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| {
            format!(
                "{}: {e} (an existing key is never replaced; phones are subscribed to it)",
                path.display()
            )
        })?;
    f.write_all(pem.as_bytes()).map_err(|e| e.to_string())?;
    println!("private key written to {}", path.display());
    println!("public key (apps fetch it from /v1/push/config): {public}");
    Ok(())
}

/// A consistent snapshot of a SQLite store, in memory and migrated to this
/// build's schema. The file itself is opened read-only and never changed.
fn snapshot(path: &std::path::Path) -> Result<rusqlite::Connection, String> {
    let src = rusqlite::Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("{}: {e}", path.display()))?;
    let mut copy = rusqlite::Connection::open_in_memory().map_err(|e| e.to_string())?;
    {
        let b = rusqlite::backup::Backup::new(&src, &mut copy).map_err(|e| e.to_string())?;
        b.run_to_completion(256, std::time::Duration::from_millis(0), None)
            .map_err(|e| e.to_string())?;
    }
    let version: i64 = copy
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(|e| e.to_string())?;
    if version as usize > db::migrations() {
        return Err(format!(
            "{} is at schema {version}, newer than this build ({})",
            path.display(),
            db::migrations()
        ));
    }
    copy.pragma_update(None, "foreign_keys", "ON")
        .map_err(|e| e.to_string())?;
    db::migrate(&mut copy)
        .map_err(|e| format!("bringing the snapshot to schema {}: {e}", db::migrations()))?;
    let broken: i64 = copy
        .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
            r.get(0)
        })
        .map_err(|e| e.to_string())?;
    if broken > 0 {
        return Err(format!(
            "{} has {broken} rows whose foreign keys point nowhere; fix them in SQLite first",
            path.display()
        ));
    }
    eprintln!(
        "source: {} (schema {version}{})",
        path.display(),
        if version as usize == db::migrations() {
            ""
        } else {
            ", migrated in memory"
        }
    );
    Ok(copy)
}

fn migrate_to_surreal(cfg: &Config, args: &[String]) -> Result<(), String> {
    use talyon_hub::storage::{migrate, surreal};
    let from = arg(args, "--from")
        .map(PathBuf::from)
        .unwrap_or_else(|| cfg.data_dir.join("hub.db"));
    let samples: usize = arg(args, "--samples")
        .map(|s| s.parse().map_err(|_| "--samples must be a number"))
        .transpose()?
        .unwrap_or(25);
    let dry = args.iter().any(|a| a == "--dry-run");
    let verify_only = args.iter().any(|a| a == "--verify-only");
    let target = match (dry, arg(args, "--into")) {
        (true, Some(_)) => return Err("--dry-run copies into memory; it takes no --into".into()),
        (true, None) => surreal::Target::memory(),
        (false, Some(url)) if url.starts_with("mem://") || url.starts_with("surrealkv://") => {
            surreal::Target {
                url,
                ns: "gd".into(),
                db: "hub_v2".into(),
                user: None,
            }
        }
        (false, Some(_)) => {
            return Err(
                "--into takes mem:// or surrealkv://DIR; a server is configured in [database]"
                    .into(),
            );
        }
        (false, None) => cfg.database.target()?,
    };
    if dry && verify_only {
        return Err("--verify-only compares an existing copy; a dry run makes a new one".into());
    }
    let src = snapshot(&from)?;
    eprintln!(
        "target: {} ns {} db {}{}",
        target.url,
        target.ns,
        target.db,
        if dry { " (dry run: in memory)" } else { "" }
    );
    let dst = surreal::SurrealConn::open(&target).map_err(|e| format!("SurrealDB: {e}"))?;
    let mut report = migrate::Report::default();
    if !verify_only {
        let started = std::time::Instant::now();
        report.copied = migrate::copy(&src, &dst).map_err(|e| format!("copy: {e}"))?;
        eprintln!("copied in {:.1} s", started.elapsed().as_secs_f64());
    }
    let checked = migrate::verify(&src, &dst, samples).map_err(|e| format!("verify: {e}"))?;
    report.checked = checked.checked;
    report.counters = checked.counters;
    print!("{}", report.render());
    if report.ok() {
        Ok(())
    } else {
        std::process::exit(2)
    }
}

fn copy_back_from_surreal(cfg: &Config, args: &[String]) -> Result<(), String> {
    use talyon_hub::storage::{migrate, surreal};
    let to = arg(args, "--to")
        .map(PathBuf::from)
        .ok_or("--to NEW.db is required")?;
    if to.exists() {
        return Err(format!(
            "{} exists; copy back into a new file and swap it in yourself",
            to.display()
        ));
    }
    let target = match arg(args, "--from-url") {
        Some(url) if url.starts_with("mem://") || url.starts_with("surrealkv://") => {
            surreal::Target {
                url,
                ns: "gd".into(),
                db: "hub_v2".into(),
                user: None,
            }
        }
        Some(_) => {
            return Err(
                "--from-url takes surrealkv://DIR; a server is configured in [database]".into(),
            );
        }
        None => cfg.database.target()?,
    };
    let src = surreal::SurrealConn::open(&target).map_err(|e| format!("SurrealDB: {e}"))?;
    let mut dst = db::open_sqlite(&to).map_err(|e| format!("{}: {e}", to.display()))?;
    let copied = migrate::copy_back(&src, &mut dst).map_err(|e| format!("copy back: {e}"))?;
    let checked = migrate::verify(&dst, &src, 25).map_err(|e| format!("verify: {e}"))?;
    let report = migrate::Report {
        copied,
        checked: checked.checked,
        counters: Vec::new(),
    };
    print!("{}", report.render());
    if report.ok() {
        Ok(())
    } else {
        std::process::exit(2)
    }
}

fn surreal_preflight(cfg: &Config, args: &[String]) -> Result<(), String> {
    use talyon_hub::storage::surreal;
    let target = match arg(args, "--into") {
        Some(url) if url.starts_with("mem://") || url.starts_with("surrealkv://") => {
            surreal::Target {
                url,
                ns: "gd".into(),
                db: "preflight".into(),
                user: None,
            }
        }
        Some(_) => {
            return Err(
                "--into takes mem:// or surrealkv://DIR; a server is configured in [database]"
                    .into(),
            );
        }
        None => cfg.database.target()?,
    };
    eprintln!("target: {} ns {} db {}", target.url, target.ns, target.db);
    let s = surreal::SurrealConn::open(&target).map_err(|e| format!("SurrealDB: {e}"))?;
    let mut failed = 0;
    for (name, ok, detail) in s.preflight() {
        if !ok {
            failed += 1;
        }
        println!("{} {name}: {detail}", if ok { "ok  " } else { "FAIL" });
    }
    if failed == 0 {
        Ok(())
    } else {
        std::process::exit(2)
    }
}

fn seed_marketplace(cfg: &Config) -> Result<(), String> {
    let c = open_db(cfg)?;
    let n = talyon_hub::scripts::seed_trader_marketplace(&c)
        .map_err(|e| format!("seed marketplace: {e}"))?;
    println!("seeded {n} trader marketplace scripts");
    Ok(())
}

/// Inspect or target ONE specific MT5 account's 2-way synced DB config without
/// touching any other user or global defaults.
///
///   gd-hub account-config get (--account ID | --login LOGIN) [--tenant ID]
///   gd-hub account-config set (--account ID | --login LOGIN) --file FILE.json [--tenant ID] [--note "..."]
fn account_config_cmd(cfg: &Config, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("");
    let tenant = arg(args, "--tenant").unwrap_or_else(|| db::PLATFORM_TENANT.to_string());
    let c = open_db(cfg)?;
    let acct = if let Some(id_s) = arg(args, "--account") {
        let id: i64 = id_s
            .parse()
            .map_err(|_| "--account must be an account id")?;
        store::account_in(&c, &tenant, id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("no account {id} in tenant {tenant}"))?
    } else if let Some(login_s) = arg(args, "--login") {
        let login: i64 = login_s
            .parse()
            .map_err(|_| "--login must be an MT5 login number")?;
        let matches = store::accounts_with_login(&c, &tenant, login).map_err(|e| e.to_string())?;
        match matches.len() {
            0 => return Err(format!("no account with login {login} in tenant {tenant}")),
            1 => matches.into_iter().next().unwrap(),
            n => {
                return Err(format!(
                    "{n} accounts match login {login}; specify --account ID"
                ));
            }
        }
    } else {
        return Err("usage: gd-hub account-config get|set (--account ID | --login LOGIN) [--tenant ID] [--file FILE.json] [--note TEXT]".into());
    };

    match sub {
        "get" => {
            let current = talyon_hub::account_config::get(&c, &acct).map_err(|e| e.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "account": acct,
                    "config": current,
                }))
                .map_err(|e| e.to_string())?
            );
            Ok(())
        }
        "set" => {
            let file = arg(args, "--file").ok_or("--file FILE.json is required")?;
            let raw = std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?;
            let doc: serde_json::Value = serde_json::from_str(&raw).map_err(|e| format!("invalid JSON: {e}"))?;
            // Accept either `{ "settings": {...}, "rulebook": [...], "note": "..." }` or a bare settings object.
            let (settings, rulebook, file_note) = if let Some(s) = doc.get("settings") {
                (
                    s.clone(),
                    doc.get("rulebook").cloned(),
                    doc.get("note").and_then(serde_json::Value::as_str).map(String::from),
                )
            } else {
                (doc, None, None)
            };
            let note = arg(args, "--note").or(file_note);
            let res = talyon_hub::account_config::put(
                &c,
                &acct,
                &talyon_hub::account_config::PutInput {
                    base_version: None,
                    force: true,
                    settings,
                    rulebook,
                    note,
                    updated_by: "cli".into(),
                    updated_actor: None,
                },
                db::now_ms(),
            )
            .map_err(|e| e.to_string())?;
            let saved = match res {
                Ok(s) => s,
                Err(talyon_hub::account_config::PutError::Bad(msg)) => return Err(msg.into()),
                Err(talyon_hub::account_config::PutError::Refused(msg)) => return Err(msg.into()),
                Err(talyon_hub::account_config::PutError::Conflict(_)) => return Err("conflict".into()),
            };
            store::audit(
                &c,
                &acct.tenant_id,
                None,
                "account_config.cli_set",
                &format!("account:{}", acct.id),
                serde_json::json!({ "version": saved.version, "login": acct.login, "note": saved.note }),
            )
            .map_err(|e| e.to_string())?;
            println!(
                "saved account {} (login {} @ {}) config v{} ({})",
                acct.id, acct.login, acct.server, saved.version, saved.note
            );
            Ok(())
        }
        _ => Err("usage: gd-hub account-config get|set (--account ID | --login LOGIN) [--tenant ID] [--file FILE.json] [--note TEXT]".into()),
    }
}

fn serve(cfg: Config) -> Result<(), String> {
    let rt = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
    rt.block_on(async move {
        let bind = cfg.bind;
        let hub = talyon_hub::load(cfg)?;
        {
            let c = hub.db.lock().unwrap();
            match talyon_hub::scripts::seed_trader_marketplace(&c) {
                Ok(n) if n > 0 => tracing::info!("seeded {n} trader marketplace scripts"),
                Ok(_) => {}
                Err(e) => tracing::warn!("seed trader marketplace: {e}"),
            }
        }
        hub.spawn_reference_poller();
        hub.spawn_ai_sweep();
        hub.news.attach_dir(&hub.cfg.data_dir);
        // Held until the hub stops: dropped, it would end the fetching.
        let (_news_on, news_off) = tokio::sync::watch::channel(false);
        tokio::spawn(hub.news.clone().run(
            std::sync::Arc::new(talyon_core::calendar_feed::HttpFetch::from_env()),
            news_off,
        ));
        hub.spawn_ops_watch();
        hub.spawn_drift_check();
        hub.spawn_quiet_watch();
        hub.spawn_live_reminders();
        hub.spawn_event_reminders();
        hub.spawn_retention();
        talyon_hub::telegram::spawn(&hub);
        talyon_hub::orderflow::feeds::spawn(&hub);
        talyon_hub::orderflow::feeds::spawn_gold(&hub);
        // A bad SurrealDB setting leaves the mirror off; the hub still serves.
        // Once SurrealDB answers reads, the one-way mirror has nothing left to do.
        let mirror_needed = hub.cfg.database.mode == "sqlite"
            || (hub.cfg.database.mode == "dual" && hub.cfg.database.reads == "sqlite");
        if !mirror_needed {
            tracing::info!("surreal mirror: off ([database] reads come from SurrealDB)");
        }
        match talyon_hub::surreal::SurrealConfig::from_env().map(|c| c.filter(|_| mirror_needed)) {
            Ok(Some(s)) => talyon_hub::surreal::spawn(&hub, s),
            Ok(None) => tracing::info!("surreal mirror: off (SURREAL_URL not set)"),
            Err(e) => tracing::warn!("surreal mirror: off: {e}"),
        }
        let listener = tokio::net::TcpListener::bind(bind)
            .await
            .map_err(|e| format!("bind {bind}: {e}"))?;
        tracing::info!("talyon-hub listening on http://{bind}");
        let app = talyon_hub::api::router(hub)
            .into_make_service_with_connect_info::<std::net::SocketAddr>();
        axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = tokio::signal::ctrl_c().await;
            })
            .await
            .map_err(|e| e.to_string())
    })
}
