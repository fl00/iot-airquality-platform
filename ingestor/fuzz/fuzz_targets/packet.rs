//! Any MQTT message: `parse_packet` must never panic, and an accepted sample must give one
//! well-formed line-protocol line (no injection through the payload) and a valid JSON event.
#![no_main]

use iot_airquality_ingestor::metrics::{stream_event_json, IngestorMetrics};
use iot_airquality_ingestor::packet::parse_packet;
use iot_airquality_ingestor::sink::format_line_protocol;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // First byte: length of the device id written in the topic; the rest is the payload.
    let Some((&n, rest)) = data.split_first() else { return };
    let (id, payload) = rest.split_at((n as usize % 32).min(rest.len()));
    let topic = format!("sensors/{}/airquality", String::from_utf8_lossy(id));

    let Ok(sample) = parse_packet(&topic, payload, &IngestorMetrics::new()) else { return };
    let line = format_line_protocol(std::slice::from_ref(&sample));
    assert!(line.ends_with('\n') && line.matches('\n').count() == 1, "{line:?}");
    assert!(line.starts_with(&format!("air_quality,device_id={} ", sample.device_id)), "{line:?}");
    assert_eq!(line.trim_end().split(' ').count(), 3, "{line:?}"); // tags, fields, timestamp
    serde_json::from_str::<serde_json::Value>(&stream_event_json(&sample)).unwrap();
});
