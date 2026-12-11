#!/usr/bin/env bash
# Runs the whole platform with simulated sensors, the dashboard listening on 0.0.0.0:8000.
# Target of the scheduled DAST scan (job `dast` in .gitlab-ci.yml), started as a CI service.
# Throwaway instances in a temporary directory: not for production.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
W="$(mktemp -d)"
TOKEN="dast-$(python3 -c 'import secrets; print(secrets.token_hex(16))')"

printf 'listener 1883 127.0.0.1\nallow_anonymous true\n' > "${W}/mosquitto.conf"
mosquitto -c "${W}/mosquitto.conf" -d
influxd --bolt-path "${W}/influxd.bolt" --engine-path "${W}/engine" --sqlite-path "${W}/influxd.sqlite" \
    --http-bind-address 127.0.0.1:8086 --reporting-disabled --log-level error &
until curl -sf http://127.0.0.1:8086/health >/dev/null; do sleep 1; done
curl -sf http://127.0.0.1:8086/api/v2/setup -H 'Content-Type: application/json' \
    -d "{\"username\":\"dast\",\"password\":\"${TOKEN}\",\"org\":\"baremetal-iot\",\"bucket\":\"airquality\",\"token\":\"${TOKEN}\"}" >/dev/null

export INFLUXDB_TOKEN="${TOKEN}"
(cd ingestor && cargo build --quiet --locked --release)
ingestor/target/release/iot-airquality-ingestor &
python3 firmware/tools/mock_publisher.py >/dev/null &
cd dashboard && exec python3 -m uvicorn main:app --host 0.0.0.0 --port 8000
