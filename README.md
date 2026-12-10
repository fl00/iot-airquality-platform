# IoT Air Quality Platform

[![CI](https://github.com/fl00/iot-airquality-platform/actions/workflows/ci.yml/badge.svg)](https://github.com/fl00/iot-airquality-platform/actions/workflows/ci.yml)

Indoor air quality monitoring on a single small host (Raspberry Pi, home server): ESP32 sensor nodes measure CO2, particulate matter, VOC, temperature, humidity and pressure; the platform stores the measurements and shows them live and over time.

**Status: V1 prototype.** The goal of V1 is an end-to-end chain that can run unattended for several weeks and produce trustworthy data. Scope decisions and deferred optimisations are recorded in [ADR 0005](docs/adr/0005-v1-scope.md); the validation procedure is in [docs/V1_VALIDATION.md](docs/V1_VALIDATION.md).

## Contents

- [Architecture](#architecture)
- [Data Contracts](#data-contracts)
- [Behaviour on Failure](#behaviour-on-failure)
- [Getting Started](#getting-started)
- [Configuration](#configuration)
- [Monitoring](#monitoring)
- [Tests](#tests)
- [Security](#security)
- [Known Limits of V1](#known-limits-of-v1)
- [Repository Layout](#repository-layout)
- [Documentation](#documentation)
- [License](#license)

## Architecture

```
 ESP32 node ──MQTT/Protobuf──► Mosquitto ──► Ingestor (Rust) ──line protocol──► InfluxDB 2
 (firmware/)                    :1883         127.0.0.1:9100                      127.0.0.1:8086
                                                   │                                   ▲
                                                   │ JSON events (SSE)                 │ InfluxQL
                                                   ▼                                   │
                                              Dashboard (Python) ──────────────────────┘
                                              127.0.0.1:8000
                                                   ▲
                                                   │ HTTP + SSE
                                              Caddy :80 ◄── browser
```

| Component | Technology | Responsibility |
| :--- | :--- | :--- |
| Sensor node | ESP32, PlatformIO, Nanopb | Reads BME680, SCD41 and PMS7003; publishes one packet every 5 s; buffers on flash while offline |
| Broker | Mosquitto | MQTT transport, authenticated |
| Ingestor | Rust, Tokio, Prost | Only MQTT subscriber. Validates packets, writes to InfluxDB in batches, computes the AQI level, publishes the live event stream and Prometheus metrics |
| Storage | InfluxDB 2 | Time series, 90-day retention |
| Dashboard | Python, FastHTML, HTMX, uPlot | Live cards and history charts (interface in French). Reads the ingestor stream and InfluxDB; has no MQTT or Protobuf dependency |
| Reverse proxy | Caddy | Single HTTP entry point |

Only two ports are reachable from the network: 1883 (sensors) and 80 (browsers). Everything else listens on `127.0.0.1`.

## Data Contracts

The platform has three interfaces. Each has exactly one definition.

### 1. Sensor node to ingestor (MQTT, Protobuf)

- Topic: `sensors/<device_id>/airquality`, one `AirQualityPacket` per message, about 70 bytes.
- Schema: [`contracts/proto/air_quality.proto`](contracts/proto/air_quality.proto). It is the reference; field semantics are documented there.
- `device_id` matches `[A-Za-z0-9_-]{1,31}` and must equal the id in the topic.
- A field whose sensor is missing is `0`, and `status` is `STATUS_DEGRADED`.
- `base_timestamp_sec` is `0` until the node clock is synchronised; the ingestor then uses the reception time.

### 2. Ingestor to InfluxDB (line protocol)

Measurement `air_quality`, tag `device_id`, timestamp in nanoseconds.

| Field | Type | Unit | Note |
| :--- | :--- | :--- | :--- |
| `co2` | integer | ppm | Omitted when the node reports 0 (sensor missing) |
| `pressure` | float | hPa | Omitted when the node reports 0 (sensor missing) |
| `temperature` | float | °C | |
| `humidity` | float | % | |
| `pm25`, `pm10` | float | µg/m³ | |
| `tvoc` | float | ppb | BSEC breath-VOC equivalent |
| `iaq` | float | | BSEC static IAQ index, 0 to 500. Diagnostic: stored to check the VOC thresholds, not used for the AQI level |
| `iaq_accuracy` | integer | | BSEC calibration state, 0 (not calibrated) to 3 (fully calibrated) |
| `battery_mv` | integer | mV | 0 = mains powered |
| `rssi` | integer | dBm | |
| `status` | integer | | `SensorStatus` value: 0 OK, 1 warming up, 2 degraded, 3 fault |
| `seq` | integer | | Packet counter of the node. A step above 1 is a gap (lost packets); a drop back to 1 is a node reboot |

### 3. Ingestor live stream (HTTP, Server-Sent Events)

`GET http://127.0.0.1:9100/stream` sends one JSON object per accepted packet:

```json
{"device_id":"kitchen","timestamp_ns":1794000000000000000,"sequence_number":42,"co2_ppm":650,
 "temperature_celsius":21.5,"humidity_percent":45.0,"pm25_ug_m3":3.0,"pm10_ug_m3":5.0,
 "tvoc_ppb":500.0,"pressure_hpa":1013.2,"static_iaq":42.0,"iaq_accuracy":3,"battery_millivolts":0,"rssi_dbm":-60,
 "status":0,"aqi_level":1}
```

`aqi_level` (1 excellent to 5 bad) is the worst of the CO2, PM2.5 and VOC sub-levels. It is computed in one place, `compute_aqi_level` in [`ingestor/src/metrics.rs`](ingestor/src/metrics.rs); thresholds and their rationale are in the [air quality guide](docs/AIR_QUALITY_GUIDE_EN.md).

The same port serves `GET /metrics` (Prometheus text format).

## Behaviour on Failure

| Situation | Behaviour | Data lost |
| :--- | :--- | :--- |
| Node loses Wi-Fi or the broker | Packets are appended to a 512 KB flash queue (about 10 h) and replayed on reconnection | None up to 10 h; beyond, the queue is cleared and restarts |
| Node Wi-Fi stays down for 15 minutes | The node reboots (the automatic reconnection can stay stuck). The flash queue, the clock and the sensor calibration survive | None |
| Node has no synchronised clock and is offline | Packets are not queued (they could not be dated on replay) | Yes, until NTP has synchronised once |
| A sensor is disconnected | Its fields are 0, `status` = degraded; CO2 and pressure are not stored; the dashboard shows "Capteur manquant" | That sensor's values only |
| Node stops publishing | Dashboard shows "Hors ligne" after 30 s | — |
| Invalid packet (bad id, topic mismatch, non-finite value, timestamp beyond 2262, undecodable) | Dropped and counted in `iot_packets_dropped_total` | That packet |
| InfluxDB rejects a batch (malformed, or older than the retention period) | Batch dropped and logged; not retried | That batch |
| InfluxDB unreachable or failing | Up to 5,000 samples are kept in memory (about 7 h for one node) and retried every 30 s | None up to the buffer size; then the oldest samples |
| Ingestor stopped (`systemctl stop`, Ctrl-C) | Pending batch is written before exit | None for accepted packets |
| Ingestor or broker down | The node cannot tell that nobody listens | Yes, for the duration |
| InfluxDB has no data for a chart | Empty chart; values are never synthesised | — |

## Getting Started

### Prerequisites

- Rust toolchain, Python 3.10+, Mosquitto, InfluxDB 2.x (`mosquitto` and `influxd` binaries are also used by the tests)
- For the firmware: PlatformIO (`pipx install platformio`)

### Local run with simulated sensors

```bash
cp .env.example .env                               # then set INFLUXDB_TOKEN
pip install -r dashboard/requirements.txt paho-mqtt protobuf
make build                                         # release build of the ingestor
make start                                         # ingestor + dashboard + 3 simulated sensors (Mosquitto and InfluxDB must be running)
```

Open `http://localhost:8000/`. `make status`, `make logs` and `make stop` manage the stack; `make help` lists every target.

### Real sensor node

Wiring, firmware build and commissioning are described in [`hardware/README.md`](hardware/README.md) (French). In short:

```bash
cd firmware
cp include/secrets.example.h include/secrets.h     # Wi-Fi, broker address, DEVICE_ID
pio run -e esp32dev -t upload && pio device monitor
```

### Deployment on a dedicated host

```bash
make build && sudo ./deploy/deploy-baremetal.sh
```

See [`deploy/README.md`](deploy/README.md). For a Mac host, see [`deploy/MACOS_VM.md`](deploy/MACOS_VM.md).

## Configuration

All settings are environment variables. An invalid value stops the service at start-up. Locally they are read from `.env`; in production from `/etc/iot-airquality/env`.

| Variable | Default | Used by | Purpose |
| :--- | :--- | :--- | :--- |
| `INFLUXDB_TOKEN` | none, required | ingestor, dashboard | InfluxDB API token. Services refuse to start without it |
| `INFLUXDB_URL` | `http://127.0.0.1:8086` | ingestor, dashboard | |
| `INFLUXDB_ORG` | `baremetal-iot` | ingestor | |
| `INFLUXDB_BUCKET` | `airquality` | ingestor, dashboard | |
| `MQTT_BROKER_HOST` / `MQTT_BROKER_PORT` | `127.0.0.1` / `1883` | ingestor, simulator | |
| `MQTT_USER` / `MQTT_PASSWORD` | unset | ingestor, simulator | Required when the broker enforces authentication (always in production) |
| `INGESTOR_BATCH_SIZE` | `12` | ingestor | Samples per InfluxDB write |
| `INGESTOR_FLUSH_INTERVAL_SECS` | `30` | ingestor | Maximum delay before a write, and retry period |
| `METRICS_PORT` | `9100` | ingestor, dashboard, health report | Ingestor HTTP port on `127.0.0.1` |
| `ALERT_URL` | unset | health report | Where alerts are POSTed (production only) |

Sensor node settings (pins, intervals, credentials) are compile-time constants in `firmware/include/config.h` and `secrets.h`.

## Monitoring

Every morning a systemd timer runs [`deploy/health-report.py`](deploy/health-report.py). It appends one line per node to `/var/lib/iot-airquality/health.csv` (points stored over 24 h, completeness, packets lost, node reboots, ingestor counters, disk usage, service restarts) and raises an alert when a node is silent, completeness is below 99 %, InfluxDB writes are failing or the disk is nearly full.

An alert marks the unit as failed (`systemctl --failed`) and is written to the journal. If `ALERT_URL` is set in `/etc/iot-airquality/env`, the alert text is also POSTed there (an [ntfy](https://ntfy.sh) topic URL or any webhook).

## Tests

```bash
make test
```

| Check | Covers |
| :--- | :--- |
| Ingestor unit tests | Packet validation, line protocol, AQI thresholds, stream event |
| End-to-end test (`scripts/e2e_test.py`) | A packet published over MQTT is stored in InfluxDB and shown by the dashboard; rejected packets; InfluxDB outage and recovery; real history query; daily health report and its alert; flush on SIGTERM. Runs against private, temporary instances of Mosquitto and InfluxDB: an existing database is never touched |
| Firmware host test (`firmware/test_host/run.sh`) | Sensor parsers and Protobuf encoding, decoded by the Python bindings. Runs when `NANOPB_DIR` is set |

Security checks run in GitLab CI: Secret Detection, SAST and Dependency Scanning (with licences) in every pipeline, enforced by a security policy; fuzzing of the ingestor's packet decoding and of the firmware sensor parsers (`ingestor/fuzz`, `firmware/test_host/fuzz.sh`) every week; a DAST scan of the dashboard, running against the whole platform with simulated sensors (`scripts/dast-target.sh`), every month.

Releases (tag `vX.Y.Z`) publish the ingestor binaries with a CycloneDX SBOM of the ingestor and of the firmware, all signed with Sigstore; see [deploy/README.md](deploy/README.md#releases). Firmware libraries are pinned to exact versions.

Not covered by automation: the firmware on real hardware, and the browser side (JavaScript is only syntax-checked). Both are part of the [V1 validation](docs/V1_VALIDATION.md).

## Security

| Threat | Measure |
| :--- | :--- |
| Secrets in the repository | None. Tokens and passwords are generated at deployment and stored in `/etc/iot-airquality/` (root-owned) |
| Rogue MQTT client | Broker requires a user and password; the ingestor rejects packets whose topic id differs from the payload id |
| Injection through the device id | Ids are restricted to `[A-Za-z0-9_-]` by the ingestor before storage, and again by the dashboard before any query |
| Exposure of internal services | Ingestor, InfluxDB and dashboard listen on `127.0.0.1` only |
| Resource exhaustion | Bounded queues everywhere; at most 64 concurrent live-stream browsers |
| Host compromise through a service | systemd units run as an unprivileged user with `ProtectSystem=strict`, `NoNewPrivileges` and a memory limit |

V1 assumes a trusted LAN: MQTT and the dashboard are not encrypted, and the dashboard has no login. See the limits below before exposing anything to the internet.

## Known Limits of V1

- No TLS on MQTT or HTTP, no dashboard authentication.
- Samples buffered by the ingestor are held in memory: a crash or power cut while InfluxDB is down loses them.
- The ingestor uses a clean MQTT session: packets sent while it is down are lost.
- The node publishes with MQTT QoS 0: after a Wi-Fi drop, packets sent before the node detects the loss (up to about 45 s) are neither delivered nor queued.
- The dashboard forgets its sensor list on restart; cards reappear with the next packet (within 5 s).
- VOC thresholds are derived from two published BSEC readings and must be confirmed on real sensors. The `iaq` and `iaq_accuracy` fields are stored for that purpose (see the validation guide).
- Firmware has been compiled but not yet run on hardware.
- No remote access: the host is reachable from its LAN only. A private overlay network is planned for V2 (ADR 0005).

## Repository Layout

```
contracts/    Protobuf schema (reference for the wire format) and binding generator
firmware/     ESP32 firmware, simulator (tools/mock_publisher.py), host test
hardware/     Carrier PCB and enclosure generators, bill of materials, commissioning (French)
ingestor/     Rust service: MQTT -> InfluxDB + live stream
dashboard/    FastHTML web application
deploy/       Deployment script, systemd units, Mosquitto and Caddy configuration
scripts/      Local stack controller, test runner, end-to-end test
docs/         Architecture decision records, air quality guide, V1 validation
```

## Documentation

| Document | Content |
| :--- | :--- |
| [docs/V1_VALIDATION.md](docs/V1_VALIDATION.md) | Commissioning, weekly checks, exit criteria, feedback log |
| [docs/adr/](docs/adr/) | Architecture decision records. [ADR 0005](docs/adr/0005-v1-scope.md) defines the V1 scope and lists the deferred optimisations |
| [docs/AIR_QUALITY_GUIDE_EN.md](docs/AIR_QUALITY_GUIDE_EN.md) ([FR](docs/AIR_QUALITY_GUIDE.md)) | Indicators, health thresholds, AQI levels |
| [hardware/README.md](hardware/README.md) | Sensor node: parts, wiring, PCB, enclosure (French) |
| Component READMEs | [contracts](contracts/README.md), [firmware](firmware/README.md), [ingestor](ingestor/README.md), [dashboard](dashboard/README.md), [deploy](deploy/README.md) |

## License

Released under the [MIT License](LICENSE). The firmware links the Bosch BSEC library, which is proprietary and has its own licence terms.
