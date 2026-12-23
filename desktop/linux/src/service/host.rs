//! The engine, in this process. Starting and stopping wait for it, so neither
//! may be called from the thread that draws.

use serde_json::{json, Value};
use std::ffi::{c_char, CStr, CString};
use std::sync::{Arc, Mutex};
use talyon_desktop_ffi::{gd_desktop_hosted_tick, hosted};

use crate::core::markets::{now_ms, Quote};

/// Answers what the engine asks of a paper account.
pub type Answerer = Arc<dyn Fn(&str) -> Value + Send + Sync>;

pub trait Host: Send + Sync {
    fn start(&self, config: &str) -> Result<u16, String>;
    fn start_paper(&self, config: &str, answer: Answerer) -> Result<u16, String>;
    fn stop(&self);
}

/// The library calls back without saying for whom, so there is one at a time.
static ANSWER: Mutex<Option<Answerer>> = Mutex::new(None);

extern "C" fn asked(id: i64, request: *const c_char) {
    if request.is_null() {
        return;
    }
    // The text is only there until this returns.
    let request = unsafe { CStr::from_ptr(request) }
        .to_string_lossy()
        .into_owned();
    let answer = ANSWER.lock().unwrap_or_else(|e| e.into_inner()).clone();
    std::thread::spawn(move || {
        // Unknown is never taken as refused.
        let reply = answer
            .and_then(|a| {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| a(&request))).ok()
            })
            .unwrap_or_else(|| json!({ "unknown": true }));
        hosted::answer(id, reply);
    });
}

/// A public price, for a paper account to trade at.
pub fn price(q: &Quote) {
    if let Ok(symbol) = CString::new(q.symbol.as_str()) {
        gd_desktop_hosted_tick(symbol.as_ptr(), q.bid, q.ask, now_ms());
    }
}

pub struct InProcess;

impl Host for InProcess {
    fn start(&self, config: &str) -> Result<u16, String> {
        self.stop();
        talyon_desktop_ffi::start_host_json(config)
    }

    fn start_paper(&self, config: &str, answer: Answerer) -> Result<u16, String> {
        // Asked to start while one runs, the library hands back the old one: another account's.
        self.stop();
        *ANSWER.lock().unwrap_or_else(|e| e.into_inner()) = Some(answer);
        talyon_desktop_ffi::start_hosted_json(config, asked)
    }

    fn stop(&self) {
        talyon_desktop_ffi::stop_host();
        *ANSWER.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}
