use talyon_core::host::build_transport;
use talyon_core::settings::TransportConfig;
use talyon_core::transport_switch::{
    Choice, DeskTransports, TransportMode, ready, save_choice, startup_mode,
};

#[test]
fn a_legacy_bridge_configuration_cannot_construct_a_broker_session() {
    let config: TransportConfig =
        serde_json::from_str(r#"{"kind":"bridge","url":"http://127.0.0.1:8701","token":"legacy"}"#)
            .unwrap();
    let error = match build_transport(&config, &[]) {
        Ok(_) => panic!("retired bridge unexpectedly constructed"),
        Err(error) => error,
    };
    assert!(error.contains("retired"));
    assert!(ready(&config).unwrap_err().contains("retired"));
}

#[test]
fn defaults_and_selectors_only_offer_supported_broker_transports() {
    assert!(matches!(
        TransportConfig::default(),
        TransportConfig::Mt5Native { .. }
    ));
    assert_eq!(
        TransportMode::SELECTABLE,
        [TransportMode::Webterm, TransportMode::Native]
    );
    let transports = DeskTransports::from_lookup(|_| None);
    let retired = transports
        .config(TransportMode::Bridge)
        .expect("preserve the retired choice for diagnosis");
    assert!(build_transport(&retired, &[]).is_err());
    assert!(transports.readiness(TransportMode::Bridge).is_err());
}

#[test]
fn a_recorded_bridge_choice_is_reported_instead_of_reinterpreted() {
    let directory = tempfile::tempdir().unwrap();
    save_choice(
        directory.path(),
        &Choice {
            mode: TransportMode::Bridge,
            previous: None,
            at_ms: 0,
            note: String::new(),
        },
    )
    .unwrap();
    assert_eq!(startup_mode(None, directory.path()), TransportMode::Bridge);
    let config = DeskTransports::from_lookup(|_| None)
        .config(TransportMode::Bridge)
        .unwrap();
    assert!(build_transport(&config, &[]).is_err());
    assert_eq!(
        startup_mode(Some("native"), directory.path()),
        TransportMode::Native
    );
}
