//! IoT Air Quality ingestor.
//!
//! MQTT (Protobuf) -> validation -> InfluxDB (batched line protocol)
//!                               -> live JSON stream for the dashboard (`/stream`)

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS};
use tokio::net::TcpListener;
use tokio::signal::unix::{signal, SignalKind};
use tokio::sync::{broadcast, mpsc};
use tokio::time::{interval, MissedTickBehavior};
use tracing::{error, info, warn};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use iot_airquality_ingestor::config::AppConfig;
use iot_airquality_ingestor::metrics::{self, IngestorMetrics};
use iot_airquality_ingestor::packet::parse_packet;
use iot_airquality_ingestor::sink::{InfluxDbSink, MetricSample, WriteError};

const MQTT_TOPIC: &str = "sensors/+/airquality";
const MQTT_CLIENT_ID: &str = "iot-airquality-ingestor";

/// Samples kept in memory while InfluxDB is unreachable (about 7 h for one sensor at 5 s).
const MAX_BUFFERED_SAMPLES: usize = 5000;

/// Writes the buffer to InfluxDB. Returns false when the samples were kept for a later retry.
async fn flush(
    sink: &InfluxDbSink,
    metrics: &IngestorMetrics,
    buffer: &mut Vec<MetricSample>,
) -> bool {
    if buffer.is_empty() {
        return true;
    }
    let start = Instant::now();
    let res = sink.write_batch(buffer).await;
    metrics.record_batch_result(
        buffer.len() as u64,
        start.elapsed().as_millis() as u64,
        res.is_ok(),
    );
    let written = match res {
        Ok(()) => true,
        Err(WriteError::Rejected(detail)) => {
            error!(
                "[Influx] {} samples rejected and dropped: {}",
                buffer.len(),
                detail
            );
            true
        }
        Err(WriteError::Retryable(detail)) => {
            warn!(
                "[Influx] Write failed, {} samples kept for retry: {}",
                buffer.len(),
                detail
            );
            false
        }
    };
    if written {
        buffer.clear();
    }
    metrics
        .influx_buffered_samples
        .store(buffer.len() as u64, Ordering::Relaxed);
    written
}

/// Batches samples and writes them to InfluxDB when `batch_size` is reached or every
/// `flush_secs`. After a failed write, retries happen on the timer only.
async fn run_batch_writer(
    mut rx: mpsc::Receiver<MetricSample>,
    sink: InfluxDbSink,
    metrics: Arc<IngestorMetrics>,
    batch_size: usize,
    flush_secs: u64,
) {
    let mut buffer: Vec<MetricSample> = Vec::with_capacity(batch_size);
    let mut ticker = interval(Duration::from_secs(flush_secs));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut write_failed = false;

    loop {
        tokio::select! {
            sample = rx.recv() => {
                let Some(sample) = sample else {
                    // Channel closed: shutdown. One last attempt to write what is pending.
                    flush(&sink, &metrics, &mut buffer).await;
                    return;
                };
                buffer.push(sample);
                if buffer.len() > MAX_BUFFERED_SAMPLES {
                    let excess = buffer.len() - MAX_BUFFERED_SAMPLES;
                    buffer.drain(..excess);
                    warn!("[Influx] Retry buffer full: dropped {} oldest samples.", excess);
                }
                if buffer.len() >= batch_size && !write_failed {
                    write_failed = !flush(&sink, &metrics, &mut buffer).await;
                }
            }
            _ = ticker.tick() => {
                write_failed = !flush(&sink, &metrics, &mut buffer).await;
            }
        }
    }
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with(tracing_subscriber::fmt::layer().compact())
        .init();

    let config = AppConfig::from_env();
    info!(
        "Starting: MQTT={}:{} topic='{}' InfluxDB={} http=127.0.0.1:{}",
        config.mqtt_host, config.mqtt_port, MQTT_TOPIC, config.influx_url, config.http_port
    );

    let metrics = IngestorMetrics::new();
    let (stream_tx, _) = broadcast::channel::<Arc<String>>(512);
    // Local consumers only: the dashboard runs on the same host. A busy port stops the
    // service, since the dashboard would otherwise stay empty without explanation.
    let listener = TcpListener::bind(("127.0.0.1", config.http_port)).await?;
    tokio::spawn(metrics::run_http_server(
        listener,
        metrics.clone(),
        stream_tx.clone(),
    ));

    // The channel decouples MQTT reception from InfluxDB I/O.
    let (sample_tx, sample_rx) = mpsc::channel::<MetricSample>(1024);
    let writer = tokio::spawn(run_batch_writer(
        sample_rx,
        InfluxDbSink::new(&config),
        metrics.clone(),
        config.batch_size,
        config.flush_interval_secs,
    ));

    let mut mqtt_options = MqttOptions::new(MQTT_CLIENT_ID, &config.mqtt_host, config.mqtt_port);
    mqtt_options.set_keep_alive(Duration::from_secs(15));
    mqtt_options.set_clean_session(true);
    if let (Some(user), Some(password)) = (&config.mqtt_user, &config.mqtt_password) {
        mqtt_options.set_credentials(user, password);
    }
    let (mqtt_client, mut eventloop) = AsyncClient::new(mqtt_options, 100);

    // systemd stops services with SIGTERM; Ctrl-C sends SIGINT. Both flush the pending batch.
    let mut sigterm = signal(SignalKind::terminate())?;
    let mut shutdown = std::pin::pin!(async {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = sigterm.recv() => {}
        }
    });

    loop {
        tokio::select! {
            _ = &mut shutdown => {
                info!("Termination signal received, flushing pending samples.");
                break;
            }
            event = eventloop.poll() => match event {
                Ok(Event::Incoming(Packet::ConnAck(_))) => {
                    // Sessions are clean: the subscription must be renewed after every reconnect.
                    match mqtt_client.subscribe(MQTT_TOPIC, QoS::AtLeastOnce).await {
                        Ok(()) => info!("[MQTT] Connected; subscribed to '{}'.", MQTT_TOPIC),
                        Err(e) => error!("[MQTT] Subscribe failed: {}", e),
                    }
                }
                Ok(Event::Incoming(Packet::Publish(publish))) => {
                    metrics.record_packet_received();
                    match parse_packet(&publish.topic, &publish.payload, &metrics) {
                        Ok(sample) => {
                            let _ = stream_tx.send(Arc::new(metrics::stream_event_json(&sample)));
                            if sample_tx.send(sample).await.is_err() {
                                error!("Batch writer stopped unexpectedly.");
                                break;
                            }
                        }
                        Err(reason) => warn!("[MQTT] Dropped packet on '{}': {}", publish.topic, reason),
                    }
                }
                Ok(_) => {}
                Err(e) => {
                    warn!("[MQTT] Connection error: {}. Retrying in 1 s.", e);
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        }
    }

    drop(sample_tx); // closes the channel: the writer flushes and exits
    let _ = writer.await;
    info!("Stopped cleanly.");
    Ok(())
}
