use crate::services::payload::Meter;

#[test]
fn simultaneous_streams_keep_independent_payload_bounds() {
    let first = Meter::new();
    let second = Meter::new();
    let a = first.retain(65_536);
    let b = second.retain(8_388_608);
    first.observe_external(65_536);
    let c = first.retain(31_337);
    assert_eq!(first.upper_bound(), 65_536 + 31_337 + 65_536);
    assert_eq!(second.upper_bound(), 8_388_608);
    drop((a, b, c));
    assert_eq!(first.current(), 0);
    assert_eq!(second.current(), 0);
    assert_eq!(first.upper_bound(), 162_409);
}

#[tokio::test]
async fn cancellation_releases_queued_payload_without_erasing_the_peak() {
    let meter = Meter::new();
    let (sender, receiver) = tokio::sync::mpsc::channel(2);
    sender.send(meter.retain(65_536)).await.unwrap();
    sender.send(meter.retain(65_536)).await.unwrap();
    let blocked = meter.retain(65_536);
    assert_eq!(meter.current(), 3 * 65_536);
    drop(receiver);
    drop(blocked);
    assert_eq!(meter.current(), 0);
    assert_eq!(meter.upper_bound(), 3 * 65_536);
}
