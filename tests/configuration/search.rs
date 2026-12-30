use super::Fixture;
use openmis_server::config::Config;
#[test]
fn search_budgets_are_validated_and_independently_configurable() {
    let f = Fixture::new();
    let defaults = Config::load(f.input()).unwrap();
    let mut input = f.input();
    input
        .environment
        .insert("OPENMIS_SEARCH_BATCH_SIZE".into(), "16".into());
    input
        .environment
        .insert("OPENMIS_SEARCH_POLL_INTERVAL_MS".into(), "2500".into());
    input
        .overrides
        .insert("search.batch_size".into(), "8".into());
    let configured = Config::load(input).unwrap();
    assert_eq!(configured.search.batch_size, 8);
    assert_eq!(configured.search.poll_interval_ms, 2500);
    assert_eq!(defaults.search.batch_size, 32);
    assert_eq!(
        Config::load(f.input()).unwrap().search.poll_interval_ms,
        1000
    );
    for (key, value) in [
        ("search.batch_size", "257"),
        ("search.max_scan", "200"),
        ("search.max_native_bytes", "100"),
        ("search.max_response_bytes", "8388609"),
        ("search.deadline_seconds", "61"),
        ("search.lease_seconds", "89"),
        ("search.poll_interval_ms", "0"),
    ] {
        let mut input = f.input();
        input.overrides.insert(key.into(), value.into());
        assert_eq!(Config::load(input).unwrap_err().setting, key);
    }
}
