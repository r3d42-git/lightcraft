//! R3D presents What's New locally and opens release information in the browser only on request.
//! Exercise the real menu commands and the host link opener, including an unavailable browser.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::headless::Headless;
use crate::{LightcraftApp, Services};

const SETTLE: Duration = Duration::from_secs(60);
const RELEASES: &str = "https://github.com/storytold/lightcraft/releases";

fn with_host(answer: Result<(), String>) -> (Headless, Arc<Mutex<Vec<String>>>) {
    let opened: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = opened.clone();
    let services = Services {
        png: None,
        open_url: Some(Box::new(move |url: &str| {
            seen.lock().unwrap().push(url.to_string());
            answer.clone()
        })),
        ..Default::default()
    };
    let mut h = Headless::new(LightcraftApp::new(lightcraft_engine::Session::new(), services), [1200.0, 800.0], 1.0);
    h.settle(SETTLE);
    (h, opened)
}

#[test]
fn whats_new_stays_in_the_app_without_opening_a_browser() {
    let (mut h, opened) = with_host(Ok(()));
    let reply = crate::menubar::run_item(&mut h.app, "app.whatsNew", serde_json::json!({})).unwrap();
    assert!(reply["text"].as_str().is_some_and(|text| !text.is_empty()));
    assert!(matches!(h.app.ui.dialog, Some(crate::state::Dialog::WhatsNew)));
    assert!(opened.lock().unwrap().is_empty());
}

#[test]
fn manual_update_opens_release_information_through_the_host_once() {
    let (mut h, opened) = with_host(Ok(()));
    crate::menubar::run_native_command(&mut h.app, "app.checkForUpdates", serde_json::json!({}));
    h.step();
    assert_eq!(*opened.lock().unwrap(), vec![RELEASES.to_string()]);
    assert!(!crate::updates_ui::blocks_input(&h.app));
}

#[test]
fn a_link_the_host_cant_open_shows_an_error() {
    let (mut h, opened) = with_host(Err("no browser".into()));
    crate::menubar::run_native_command(&mut h.app, "app.checkForUpdates", serde_json::json!({}));
    assert_eq!(*opened.lock().unwrap(), vec![RELEASES.to_string()]);
    let toast = h.app.ui.toast.as_ref().map(|t| t.0.clone()).unwrap_or_default();
    assert!(toast.contains(RELEASES) && toast.contains("no browser"), "{toast:?}");
}
