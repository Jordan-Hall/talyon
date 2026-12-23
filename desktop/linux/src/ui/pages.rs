//! Which page an address opens.

use gtk::prelude::*;
use gtk4 as gtk;

use super::kit::*;
use super::{
    accounts, admin, ai, chart_page, history, home, journal, learn, markets, monitor, replay,
    rules, scripts, settings, shared, signals, strategies, ticket, trades,
};

pub fn build(path: &str, what: &str) -> gtk::Widget {
    match path {
        "/" => home::page(),
        "/calendar" => markets::calendar_page(),
        "/signals" => signals::page(),
        "/signals/performance" => signals::channels(),
        "/signals/settings" => signals::settings(),
        "/chart" => chart_page::page(),
        "/markets" => markets::page(),
        "/alerts" => markets::alerts_page(),
        "/ai" => ai::page(),
        "/shared-charts" => shared::page(),
        "/history" => journal::page(),
        "/history/account" => history::page(),
        "/history/replay" => replay::page(),
        "/rules" => rules::page(),
        "/rules/management" => rules::management(),
        "/rules/guardian" => rules::guardian(),
        "/trade" => trades::page(),
        "/trade/new" => ticket::page(what),
        "/strategies" => strategies::page(),
        "/strategies/build" => strategies::build_page(),
        "/scripts" => scripts::page(),
        "/scripts/studio" => scripts::studio(""),
        "/scripts/marketplace" => scripts::market(),
        "/training" => learn::training(),
        "/live-calls" => learn::live_calls(),
        "/events" => learn::events(),
        "/traders" => learn::traders(),
        "/admin" => admin::page(),
        "/monitor" => monitor::page(),
        "/settings" => settings::front(),
        "/settings/accounts" => accounts::page_accounts(what),
        "/settings/appearance" => settings::appearance(),
        "/settings/chart" => settings::chart(),
        "/settings/ai" => settings::access(),
        "/settings/data" => settings::data(),
        "/settings/about" => settings::about(),
        "/account/details" => settings::details(),
        "/account/security" => settings::security(),
        _ if path.starts_with("/channels/") => signals::channel(&path[10..]),
        _ if path.starts_with("/scripts/studio/") => scripts::studio(&path[16..]),
        _ if path.starts_with("/training/") => learn::track(&path[10..]),
        _ if path.starts_with("/journal/") => journal::entry_page(&path[9..]),
        _ => page(&[&card(&[
            &heading("There is no page here"),
            &wrapped(&[&go_button("Go to Home", "/")]),
        ])])
        .upcast(),
    }
}
