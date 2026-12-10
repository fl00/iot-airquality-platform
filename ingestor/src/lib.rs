//! Library part of the ingestor, so that the fuzz targets (`fuzz/`) can call the same code
//! as the service. The service itself is `main.rs`.

pub mod config;
pub mod metrics;
pub mod packet;
pub mod proto;
pub mod sink;
