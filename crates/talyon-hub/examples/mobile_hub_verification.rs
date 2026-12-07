//! Loopback-only, in-memory hub for the Android screen tours: the Talyon and
//! TMT brands, each with an owner and a member, every member section switched
//! on. Synthetic people only; no mail, no broker, no
//! persistent database.
//!
//!   cargo run -p gd-hub --example mobile_hub_verification -- [port]
//!
//! Sign-ins (both brands): owner@example.invalid / member@example.invalid,
//! password `VerificationOnly-1`; new@example.invalid has the same one-time
//! password and must choose their own at sign-in.
use std::{net::SocketAddr, sync::Arc};

use talyon_hub::{auth, push::testing::RecordingPusher, store};

const PASSWORD: &str = "VerificationOnly-1";

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let port = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "9882".into())
        .parse::<u16>()?;
    let hub = talyon_hub::for_tests(
        Arc::new(RecordingPusher::default()),
        "synthetic-mobile-verification-token",
    );
    {
        let c = hub.db.lock().unwrap();
        if store::tenant(&c, "tmt")?.is_none() {
            store::create_tenant(&c, "tmt", "Partner Brand", "#D9A441")?;
        }
        let hash = auth::hash_password(PASSWORD)?;
        for tenant in [talyon_hub::db::PLATFORM_TENANT, "tmt"] {
            store::create_user(
                &c,
                tenant,
                "owner@example.invalid",
                "Verification owner",
                &hash,
                talyon_hub::caps::OWNER,
            )?;
            store::create_user(
                &c,
                tenant,
                "member@example.invalid",
                "Verification member",
                &hash,
                "customer",
            )?;
            // Set up by staff with a one-time password: must choose their own first.
            let fresh = store::create_user(
                &c,
                tenant,
                "new@example.invalid",
                "New member",
                &hash,
                "customer",
            )?;
            store::require_password_change(&c, fresh)?;
            let switches = store::Switches {
                journal: true,
                live_calls: true,
                hubs_and_events: true,
                trader_profiles: true,
                ..Default::default()
            };
            store::set_switches(&c, tenant, &switches)?;
        }
    }
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(address).await?;
    println!("Synthetic in-memory mobile verification hub: http://{address}");
    let app = talyon_hub::api::router(hub).into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, app).await?;
    Ok(())
}
