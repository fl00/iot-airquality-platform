//! Decoding and validation of one MQTT message: the only code that reads untrusted bytes.

use std::time::{SystemTime, UNIX_EPOCH};

use prost::Message;

use crate::metrics::IngestorMetrics;
use crate::proto::{AirQualityPacket, FullSample};
use crate::sink::MetricSample;

/// Timestamps below this value (2001-09-09) mean "device clock not synchronised".
const MIN_VALID_UNIX_SECS: u64 = 1_000_000_000;

/// Latest timestamp InfluxDB can store (i64 nanoseconds, 2262-04-11). A later one would
/// overflow `timestamp_ns`, and InfluxDB would reject the whole batch it is written in.
const MAX_VALID_UNIX_SECS: u64 = i64::MAX as u64 / 1_000_000_000;

/// Device ids are used as an InfluxDB tag and in dashboard URLs.
/// Same rule as the wire contract: `[A-Za-z0-9_-]{1,31}`.
pub fn is_valid_device_id(id: &str) -> bool {
    (1..=31).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn is_finite_sample(s: &FullSample) -> bool {
    [
        s.temperature_celsius,
        s.humidity_percent,
        s.pm25_ug_m3,
        s.pm10_ug_m3,
        s.tvoc_ppb,
        s.pressure_hpa,
        s.static_iaq,
    ]
    .iter()
    .all(|v| v.is_finite())
}

/// Decodes and validates one MQTT message. `Err` carries the reason for the drop.
pub fn parse_packet(
    topic: &str,
    payload: &[u8],
    metrics: &IngestorMetrics,
) -> Result<MetricSample, String> {
    let packet = AirQualityPacket::decode(payload).map_err(|e| {
        metrics.record_packet_dropped();
        format!("Protobuf decode failed: {e}")
    })?;

    if !is_valid_device_id(&packet.device_id) {
        metrics.record_packet_dropped();
        return Err("invalid device id".into());
    }
    // Anti-spoofing: the topic sensors/<id>/airquality must carry the payload id.
    if topic.split('/').nth(1) != Some(packet.device_id.as_str()) {
        metrics.record_packet_spoofed();
        return Err(format!(
            "topic does not match payload id '{}'",
            packet.device_id
        ));
    }
    let Some(full) = packet.full_sample.filter(is_finite_sample) else {
        metrics.record_packet_dropped();
        return Err(format!(
            "missing or non-finite sample from '{}'",
            packet.device_id
        ));
    };
    if packet.base_timestamp_sec > MAX_VALID_UNIX_SECS {
        metrics.record_packet_dropped();
        return Err(format!(
            "timestamp out of range from '{}'",
            packet.device_id
        ));
    }

    // A device without a synchronised clock sends 0: use the reception time instead.
    let timestamp_sec = if packet.base_timestamp_sec >= MIN_VALID_UNIX_SECS {
        packet.base_timestamp_sec
    } else {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    };
    metrics.record_packet_valid(&packet.device_id, timestamp_sec);

    Ok(MetricSample {
        device_id: packet.device_id,
        timestamp_ns: timestamp_sec * 1_000_000_000,
        sequence_number: packet.sequence_number,
        co2_ppm: full.co2_ppm,
        temperature_celsius: full.temperature_celsius,
        humidity_percent: full.humidity_percent,
        pm25_ug_m3: full.pm25_ug_m3,
        pm10_ug_m3: full.pm10_ug_m3,
        tvoc_ppb: full.tvoc_ppb,
        pressure_hpa: full.pressure_hpa,
        static_iaq: full.static_iaq,
        iaq_accuracy: full.iaq_accuracy,
        battery_millivolts: packet.battery_millivolts,
        rssi_dbm: packet.rssi_dbm,
        status: packet.status,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    fn encode(device_id: &str, pressure: f32) -> Vec<u8> {
        AirQualityPacket {
            device_id: device_id.into(),
            base_timestamp_sec: 1_794_000_000,
            full_sample: Some(FullSample {
                co2_ppm: 600,
                pressure_hpa: pressure,
                ..Default::default()
            }),
            ..Default::default()
        }
        .encode_to_vec()
    }

    #[test]
    fn device_id_charset() {
        assert!(is_valid_device_id("sensor-esp32-01"));
        assert!(is_valid_device_id("kitchen_2"));
        assert!(!is_valid_device_id(""));
        assert!(!is_valid_device_id("a b"));
        assert!(!is_valid_device_id("a,x=1"));
        assert!(is_valid_device_id(&"a".repeat(31)));
        assert!(!is_valid_device_id(&"a".repeat(32)));
    }

    #[test]
    fn valid_packet_is_accepted_with_device_time() {
        let m = IngestorMetrics::new();
        let s = parse_packet("sensors/kitchen/airquality", &encode("kitchen", 1013.0), &m).unwrap();
        assert_eq!(
            (s.device_id.as_str(), s.co2_ppm, s.timestamp_ns),
            ("kitchen", 600, 1_794_000_000_000_000_000)
        );
    }

    #[test]
    fn invalid_packets_are_rejected() {
        let m = IngestorMetrics::new();
        assert!(parse_packet("sensors/other/airquality", &encode("kitchen", 1013.0), &m).is_err());
        assert!(parse_packet("sensors/a b/airquality", &encode("a b", 1013.0), &m).is_err());
        assert!(parse_packet(
            "sensors/kitchen/airquality",
            &encode("kitchen", f32::NAN),
            &m
        )
        .is_err());
        assert!(parse_packet("sensors/kitchen/airquality", b"\xff\xff", &m).is_err());
        // Found by fuzzing: a timestamp beyond 2262 overflowed timestamp_ns.
        let mut far_future = AirQualityPacket::decode(&encode("kitchen", 1013.0)[..]).unwrap();
        far_future.base_timestamp_sec = MAX_VALID_UNIX_SECS + 1;
        assert!(parse_packet(
            "sensors/kitchen/airquality",
            &far_future.encode_to_vec(),
            &m
        )
        .is_err());
        assert_eq!(m.packets_dropped_total.load(Ordering::Relaxed), 5);
        assert_eq!(m.packets_spoofed_total.load(Ordering::Relaxed), 1);
    }
}
