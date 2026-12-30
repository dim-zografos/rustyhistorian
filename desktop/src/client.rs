// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use http_body_util::{BodyExt, Full, Limited};
use hyper::{Request, body::Bytes, client::conn::http1};
use hyper_util::rt::TokioIo;
use rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, PrivateKeyDer, ServerName, pem::PemObject},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    net::Ipv4Addr,
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio_rustls::TlsConnector;

pub type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Operator,
    TagAdmin,
    Reader,
    Backup,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub role: Role,
    pub port: u16,
    ca: PathBuf,
    certificate: PathBuf,
    key: PathBuf,
}

fn read_file(path: &Path) -> Result<Vec<u8>> {
    const LIMIT: u64 = 256 * 1024;
    if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() <= LIMIT) {
        return Err("Supply a local regular file up to 256 KiB.".into());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|_| "Cannot read the profile or its credentials.")?;
    if bytes.len() as u64 > LIMIT {
        return Err("File is too large.".into());
    }
    Ok(bytes)
}

impl Profile {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let p: Self = serde_json::from_slice(bytes)
            .map_err(|_| "Invalid local profile. Check port, role, ca, certificate and key.")?;
        if p.port == 0
            || [&p.ca, &p.certificate, &p.key].iter().any(|name| {
                !matches!(
                    name.components().collect::<Vec<_>>().as_slice(),
                    [Component::Normal(_)]
                ) || name.to_string_lossy().contains([':', '\\', '/'])
            })
        {
            return Err(
                "Choose a nonzero port and plain file names in the profile directory.".into(),
            );
        }
        Ok(p)
    }
}

pub struct Client {
    pub role: Role,
    pub port: u16,
    tls: Arc<ClientConfig>,
}

fn certs(path: &Path) -> Result<Vec<CertificateDer<'static>>> {
    let bytes = read_file(path)?;
    let certs = CertificateDer::pem_slice_iter(&bytes)
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| "Invalid certificate chain.")?;
    if certs.is_empty() {
        return Err("Missing PEM certificate.".into());
    }
    Ok(certs)
}

impl Client {
    pub fn open(path: &Path) -> Result<Self> {
        if path.to_string_lossy().starts_with("\\\\") || path.to_string_lossy().starts_with("//") {
            return Err("Network profile paths are disabled.".into());
        }
        let profile = Profile::parse(&read_file(path)?)?;
        let root = path.parent().ok_or("Missing profile folder.")?;
        let mut roots = RootCertStore::empty();
        for cert in certs(&root.join(profile.ca))? {
            roots.add(cert).map_err(|_| "Invalid CA certificate.")?;
        }
        let credentials = certs(&root.join(profile.certificate))?;
        let bytes = read_file(&root.join(profile.key))?;
        let mut keys = PrivateKeyDer::pem_slice_iter(&bytes);
        let Some(Ok(key)) = keys.next() else {
            return Err("Expected one PEM private key.".into());
        };
        if keys.next().is_some() {
            return Err("Only one private key is allowed.".into());
        }
        let tls = ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| "Cannot enable TLS 1.3.")?
        .with_root_certificates(roots)
        .with_client_auth_cert(credentials, key)
        .map_err(|_| "The certificate and key cannot be paired.")?;
        Ok(Self {
            role: profile.role,
            port: profile.port,
            tls: Arc::new(tls),
        })
    }

    pub fn probe(&self) -> Result<Value> {
        self.request(if self.role == Role::Operator {
            Operation::Status
        } else {
            Operation::Health
        })
    }

    pub fn request(&self, op: Operation) -> Result<Value> {
        let (route, body) = op.request(self.role)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "Cannot start the local client.")?;
        runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(65), self.exchange(route, body))
                .await
                .map_err(
                    |_| "The local request timed out. Check the service before repeating a change.",
                )?
        })
    }

    async fn exchange(&self, route: &str, body: Option<Value>) -> Result<Value> {
        let ip = Ipv4Addr::LOCALHOST;
        let tcp = tokio::net::TcpStream::connect((ip, self.port))
            .await
            .map_err(|_| "Cannot reach the local service. Check the port and service state.")?;
        let stream = TlsConnector::from(self.tls.clone())
            .connect(ServerName::IpAddress(ip.into()), tcp)
            .await
            .map_err(
                |_| "TLS verification failed. Check the CA, IP certificate and client identity.",
            )?;
        let (mut sender, connection) = http1::handshake(TokioIo::new(stream))
            .await
            .map_err(|_| "Cannot establish HTTP over TLS.")?;
        let task = tokio::spawn(connection);
        let payload = body.as_ref().map(Value::to_string).unwrap_or_default();
        let request = Request::builder()
            .method(if body.is_some() { "POST" } else { "GET" })
            .uri(route)
            .header("Host", format!("127.0.0.1:{}", self.port))
            .header("Content-Type", "application/json")
            .body(Full::new(Bytes::from(payload)))
            .map_err(|_| "Invalid request.")?;
        let response = sender
            .send_request(request)
            .await
            .map_err(|_| "Connection interrupted. Check the outcome before retrying.")?;
        let status = response.status();
        let bytes = Limited::new(response.into_body(), 8 * 1024 * 1024)
            .collect()
            .await
            .map_err(|_| "Incomplete or oversized response.")?
            .to_bytes();
        task.abort();
        let value: Value = serde_json::from_slice(&bytes).map_err(|_| "Invalid HTTPS response.")?;
        if !status.is_success() {
            let code = value["code"]
                .as_str()
                .filter(|v| v.len() <= 64 && v.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'))
                .unwrap_or("request_failed");
            return Err(format!("HTTP {} · {code}", status.as_u16()));
        }
        Ok(value)
    }
}

pub enum Operation {
    Health,
    Status,
    Tags(Value),
    Compare {
        tag: String,
        start: String,
        end: String,
    },
    Backup(String),
}

impl Operation {
    pub(crate) fn request(self, role: Role) -> Result<(&'static str, Option<Value>)> {
        Ok(match self {
            Self::Health => ("/v2/health", None),
            Self::Status if role == Role::Operator => ("/v2/operations/status", None),
            Self::Tags(action) if role == Role::TagAdmin => ("/v2/admin/tags", Some(action)),
            Self::Compare { tag, start, end } if role == Role::Reader => (
                "/v2/history/query",
                Some(json!({
                    "mode":"compare","tag":tag,"range":{"start_ns":start,"end_ns":end},"max_rows":512
                })),
            ),
            Self::Backup(name) if role == Role::Backup => {
                ("/v2/operations/backup", Some(json!({"name":name})))
            }
            _ => return Err("This profile is not configured for that operation.".into()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn credentials_must_stay_inside_the_profile_folder() {
        for file in [
            "../key",
            "/etc/key",
            "D:\\key",
            "..",
            "other/file",
            "k:stream",
        ] {
            let p = json!({"port":8086,"ca":"ca.pem","key":file,"certificate":"client.pem","role":"operator"});
            assert!(Profile::parse(p.to_string().as_bytes()).is_err());
        }
    }

    #[test]
    fn local_profiles_cannot_elevate_an_operation() {
        assert!(Operation::Status.request(Role::Reader).is_err());
        assert!(
            Operation::Tags(json!({"operation":"search"}))
                .request(Role::Operator)
                .is_err()
        );
        assert!(
            Operation::Backup("night".into())
                .request(Role::TagAdmin)
                .is_err()
        );
        let op = Operation::Compare {
            tag: "1".into(),
            start: "0".into(),
            end: "9".into(),
        };
        let (path, body) = op.request(Role::Reader).unwrap();
        assert_eq!(path, "/v2/history/query");
        assert_eq!(body.unwrap()["range"]["end_ns"], "9");
    }
}
