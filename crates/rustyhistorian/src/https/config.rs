// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::{BTreeSet, HashMap},
    error::Error,
    fs::{self, File},
    io::{self, Read},
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use rustls::{
    RootCertStore, ServerConfig,
    crypto::{SecureRandom, aws_lc_rs},
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    server::WebPkiClientVerifier,
};
use rustyhistorian::{MeasurementBackend, TagId};
use serde::{Deserialize, Serialize};
use tokio_rustls::TlsAcceptor;

use super::{retention::Period, wire::Decimal};

const MAX_FILE_BYTES: u64 = 256 * 1024;
const MAX_CLIENTS: usize = 256;
const MAX_TAGS_PER_READER: usize = 4096;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigFile {
    #[serde(default = "loopback")]
    listen: SocketAddr,
    #[serde(default)]
    allow_non_loopback: bool,
    #[serde(default = "archive_interval_ms")]
    archive_interval_ms: u64,
    #[serde(default)]
    ingest_group_window_ms: u64,
    #[serde(default = "query_timeout_ms")]
    query_timeout_ms: u64,
    #[serde(default)]
    retention_seconds: Option<i64>,
    retention_months: Option<u16>,
    retention_years: Option<u16>,
    backup_directory: Option<PathBuf>,
    server_certificate: PathBuf,
    server_key: PathBuf,
    client_ca: PathBuf,
    clients: Vec<ClientFile>,
}

fn loopback() -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, 8086))
}

fn archive_interval_ms() -> u64 {
    2500
}

fn query_timeout_ms() -> u64 {
    8000
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClientFile {
    certificate_sha256: String,
    permission: Rule,
}

#[derive(Deserialize)]
#[serde(tag = "role", rename_all = "snake_case", deny_unknown_fields)]
enum Rule {
    Collector { source: Decimal<i64> },
    HistoryEditor { source: Decimal<i64> },
    Reader { tags: Vec<Decimal<i64>> },
    Backup,
    Operator,
    TagAdmin,
}

pub(super) enum Permission {
    Collector(i64),
    HistoryEditor(i64),
    Reader(BTreeSet<TagId>),
    Backup,
    Operator,
    TagAdmin,
}

pub(super) struct Principal {
    pub(super) fingerprint: String,
    pub(super) permission: Permission,
}

impl Principal {
    pub(super) fn can_read(&self, tag: TagId) -> bool {
        matches!(&self.permission, Permission::Reader(tags) if tags.contains(&tag))
    }

    pub(super) fn can_write(&self, source: i64) -> bool {
        matches!(self.permission, Permission::Collector(allowed) if allowed == source)
    }

    pub(super) fn can_edit_history(&self, source: i64) -> bool {
        matches!(self.permission,Permission::HistoryEditor(id) if id==source)
    }

    pub(super) fn can_backup(&self) -> bool {
        matches!(self.permission, Permission::Backup)
    }

    pub(super) fn can_operate(&self) -> bool {
        matches!(self.permission, Permission::Operator)
    }

    pub(super) fn can_manage_tags(&self) -> bool {
        matches!(self.permission, Permission::TagAdmin)
    }
}

pub(super) struct Settings {
    pub(super) listen: SocketAddr,
    pub(super) archive_interval: Duration,
    pub(super) ingest_group_window: Duration,
    pub(super) query_timeout: Duration,
    pub(super) retention: Option<Period>,
    pub(super) backup_directory: Option<PathBuf>,
    pub(super) acceptor: TlsAcceptor,
    pub(super) clients: HashMap<String, Arc<Principal>>,
    pub(super) random: &'static dyn SecureRandom,
}

#[derive(Serialize)]
pub(super) struct ConfigSummary {
    new_store_default: MeasurementBackend,
    listen: SocketAddr,
    archive_interval_ms: u64,
    ingest_group_window_ms: u64,
    query_timeout_ms: u64,
    retention_seconds: Option<i64>,
    retention_months: Option<u16>,
    retention_years: Option<u16>,
    backup_enabled: bool,
    clients: usize,
}

impl Settings {
    pub(super) fn summary(&self) -> ConfigSummary {
        ConfigSummary {
            new_store_default: MeasurementBackend::default(),
            listen: self.listen,
            archive_interval_ms: self.archive_interval.as_millis() as u64,
            ingest_group_window_ms: self.ingest_group_window.as_millis() as u64,
            query_timeout_ms: self.query_timeout.as_millis() as u64,
            retention_seconds: match self.retention {
                Some(Period::Seconds(n)) => Some(n),
                _ => None,
            },
            retention_months: match self.retention {
                Some(Period::Months(n)) => Some(n),
                _ => None,
            },
            retention_years: match self.retention {
                Some(Period::Years(n)) => Some(n),
                _ => None,
            },
            backup_enabled: self.backup_directory.is_some(),
            clients: self.clients.len(),
        }
    }

    pub(super) fn load(path: &Path) -> Result<Self, Box<dyn Error>> {
        let config: ConfigFile = serde_json::from_slice(&read_file(path)?)?;
        if !config.listen.ip().is_loopback() && !config.allow_non_loopback {
            return Err(invalid("non-loopback listen address requires explicit opt-in").into());
        }
        if !(25..=60_000).contains(&config.archive_interval_ms) {
            return Err(invalid("archive_interval_ms must be between 25 and 60000").into());
        }
        if config.ingest_group_window_ms > 10 {
            return Err(invalid("ingest_group_window_ms must be between 0 and 10").into());
        }
        if !(25..=60_000).contains(&config.query_timeout_ms) {
            return Err(invalid("query_timeout_ms must be between 25 and 60000").into());
        }
        let retention = Period::parse(
            config.retention_seconds,
            config.retention_months,
            config.retention_years,
        )?;
        let clients = clients(config.clients)?;
        let base = path.parent().unwrap_or_else(|| Path::new("."));
        let backup_directory = config
            .backup_directory
            .map(|directory| {
                let directory = base.join(directory);
                if !fs::symlink_metadata(&directory)?.is_dir() {
                    return Err(invalid(
                        "backup_directory must be an existing regular directory",
                    ));
                }
                fs::canonicalize(directory)
            })
            .transpose()?;
        let mut roots = RootCertStore::empty();
        for root in certificates(&base.join(config.client_ca))? {
            roots.add(root)?;
        }

        let provider = Arc::new(aws_lc_rs::default_provider());
        let random = provider.secure_random;
        let verifier =
            WebPkiClientVerifier::builder_with_provider(Arc::new(roots), Arc::clone(&provider))
                .build()?;
        let mut tls = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_client_cert_verifier(verifier)
            .with_single_cert(
                certificates(&base.join(config.server_certificate))?,
                private_key(&base.join(config.server_key))?,
            )?;
        tls.alpn_protocols = vec![b"http/1.1".to_vec()];
        tls.send_tls13_tickets = 0;
        tls.max_early_data_size = 0;
        Ok(Self {
            listen: config.listen,
            archive_interval: Duration::from_millis(config.archive_interval_ms),
            ingest_group_window: Duration::from_millis(config.ingest_group_window_ms),
            query_timeout: Duration::from_millis(config.query_timeout_ms),
            retention,
            backup_directory,
            acceptor: TlsAcceptor::from(Arc::new(tls)),
            clients,
            random,
        })
    }
}

fn clients(entries: Vec<ClientFile>) -> Result<HashMap<String, Arc<Principal>>, io::Error> {
    if entries.is_empty() || entries.len() > MAX_CLIENTS {
        return Err(invalid("configure between 1 and 256 client certificates"));
    }
    let mut clients = HashMap::with_capacity(entries.len());
    for entry in entries {
        let fingerprint = entry.certificate_sha256;
        if fingerprint.len() != 64
            || !fingerprint
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(invalid(
                "certificate fingerprint must be 64 lowercase hexadecimal digits",
            ));
        }
        let permission = match entry.permission {
            Rule::Collector { source } if source.0 > 0 => Permission::Collector(source.0),
            Rule::Collector { .. } => return Err(invalid("collector source must be positive")),
            Rule::HistoryEditor { source } if source.0 > 0 => Permission::HistoryEditor(source.0),
            Rule::HistoryEditor { .. } => return Err(invalid("editor source must be positive")),
            Rule::Backup => Permission::Backup,
            Rule::Operator => Permission::Operator,
            Rule::TagAdmin => Permission::TagAdmin,
            Rule::Reader { tags } => {
                if tags.is_empty()
                    || tags.len() > MAX_TAGS_PER_READER
                    || tags.iter().any(|tag| tag.0 <= 0)
                {
                    return Err(invalid(
                        "reader must have between 1 and 4096 positive tag IDs",
                    ));
                }
                Permission::Reader(tags.into_iter().map(|tag| TagId(tag.0)).collect())
            }
        };
        let principal = Arc::new(Principal {
            fingerprint: fingerprint.clone(),
            permission,
        });
        if clients.insert(fingerprint, principal).is_some() {
            return Err(invalid("duplicate certificate fingerprint"));
        }
    }
    Ok(clients)
}

fn read_file(path: &Path) -> Result<Vec<u8>, io::Error> {
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid(
            "HTTPS credentials and configuration require regular files",
        ));
    }
    let mut data = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut data)?;
    if data.len() as u64 > MAX_FILE_BYTES {
        return Err(invalid(
            "HTTPS credential or configuration file exceeds 256 KiB",
        ));
    }
    Ok(data)
}

fn certificates(path: &Path) -> Result<Vec<CertificateDer<'static>>, Box<dyn Error>> {
    let data = read_file(path)?;
    let certificates = CertificateDer::pem_slice_iter(&data).collect::<Result<Vec<_>, _>>()?;
    if certificates.is_empty() {
        return Err(invalid("expected one or more PEM certificates").into());
    }
    Ok(certificates)
}

fn private_key(path: &Path) -> Result<PrivateKeyDer<'static>, Box<dyn Error>> {
    let data = read_file(path)?;
    let mut keys = PrivateKeyDer::pem_slice_iter(&data);
    let key = keys
        .next()
        .transpose()?
        .ok_or_else(|| invalid("expected a PEM private key"))?;
    if keys.next().is_some() {
        return Err(invalid("expected exactly one PEM private key").into());
    }
    Ok(key)
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}
