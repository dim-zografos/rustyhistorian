// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{
    fs,
    io::{BufRead, BufReader, ErrorKind},
    net::SocketAddr,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

use rcgen::{
    BasicConstraints, Certificate, CertificateParams, CertifiedIssuer, DnType,
    ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose,
};
use rustls::{ClientConfig, RootCertStore, pki_types::ServerName};
use rustyhistorian::{Engine, Limits, SourceId, TagDefinition, TagId, Value, ValueKind};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};
use tokio_rustls::TlsConnector;

#[cfg(target_os = "linux")]
use std::{os::unix::net::UnixDatagram, time::Instant};

struct Server {
    child: Child,
    #[cfg(target_os = "linux")]
    notifications: UnixDatagram,
}

#[cfg(target_os = "linux")]
impl Server {
    fn expect_notification(&self, expected: &str) {
        let mut buffer = [0; 512];
        let size = self.notifications.recv(&mut buffer).unwrap();
        let message = std::str::from_utf8(&buffer[..size]).unwrap();
        assert!(message.lines().any(|line| line == expected), "{message}");
    }

    fn graceful_stop(mut self) {
        assert!(
            Command::new("kill")
                .arg("-TERM")
                .arg(self.child.id().to_string())
                .status()
                .unwrap()
                .success()
        );
        self.expect_notification("STOPPING=1");
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            if let Some(exit) = self.child.try_wait().unwrap() {
                assert!(exit.success(), "{exit}");
                return;
            }
            assert!(
                Instant::now() < deadline,
                "RustyHistorian did not finish shutdown"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn ca() -> CertifiedIssuer<'static, KeyPair> {
    let mut params = CertificateParams::default();
    params
        .distinguished_name
        .push(DnType::CommonName, "Synthetic test CA");
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    CertifiedIssuer::self_signed(params, KeyPair::generate().unwrap()).unwrap()
}

fn leaf(
    ca: &Issuer<'_, KeyPair>,
    name: &str,
    usage: ExtendedKeyUsagePurpose,
) -> (Certificate, KeyPair) {
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new(vec![name.to_owned()]).unwrap();
    params.distinguished_name.push(DnType::CommonName, name);
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![usage];
    (params.signed_by(&key, ca).unwrap(), key)
}

fn client(
    ca: &CertifiedIssuer<'_, KeyPair>,
    leaf: Option<&(Certificate, KeyPair)>,
) -> TlsConnector {
    let mut roots = RootCertStore::empty();
    roots.add(ca.der().clone()).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_root_certificates(roots);
    let config = match leaf {
        Some((certificate, key)) => builder
            .with_client_auth_cert(
                vec![certificate.der().clone()],
                key.serialized_der().to_vec().try_into().unwrap(),
            )
            .unwrap(),
        None => builder.with_no_client_auth(),
    };
    TlsConnector::from(Arc::new(config))
}

fn start(state: &Path, config: &Path, backend: &str) -> (Server, SocketAddr) {
    let mut launch = Command::new(env!("CARGO_BIN_EXE_rustyhistorian"));
    launch
        .arg("serve")
        .arg(state)
        .arg(config)
        .stdout(Stdio::piped());
    #[cfg(target_os = "linux")]
    let notifications = {
        let path = config.with_file_name("notify.sock");
        let socket = UnixDatagram::bind(&path).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(6)))
            .unwrap();
        launch.env("NOTIFY_SOCKET", path);
        socket
    };
    let mut server = Server {
        child: launch.spawn().unwrap(),
        #[cfg(target_os = "linux")]
        notifications,
    };
    let stdout = server.child.stdout.take().unwrap();
    let (writer, reader) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(stdout).read_line(&mut line);
        let _ = writer.send(line);
    });
    let line = reader.recv_timeout(Duration::from_secs(20)).unwrap();
    let ready: Json =
        serde_json::from_str(&line).expect("native HTTPS process did not become ready");
    assert_eq!(ready["status"], "ready");
    assert_eq!(ready["backend"], backend);
    #[cfg(target_os = "linux")]
    server.expect_notification("READY=1");
    (server, ready["address"].as_str().unwrap().parse().unwrap())
}

async fn request(
    client: &TlsConnector,
    addr: SocketAddr,
    uri: &str,
    body: Option<&Json>,
) -> std::io::Result<(u16, Json)> {
    let (code, _, body) = read_response(client, addr, uri, body).await?;
    let data = serde_json::from_str(&body).map_err(std::io::Error::other)?;
    Ok((code, data))
}

async fn read_response(
    client: &TlsConnector,
    addr: SocketAddr,
    uri: &str,
    body: Option<&Json>,
) -> std::io::Result<(u16, String, String)> {
    timeout(Duration::from_secs(8), async {
        let socket = TcpStream::connect(addr).await?;
        let name = ServerName::try_from("localhost").unwrap();
        let mut stream = client.connect(name, socket).await?;
        let request = match body {
            Some(body) => {
                let body = body.to_string();
                format!(
                    "POST {uri} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
            }
            None => format!("GET {uri} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"),
        };
        stream.write_all(request.as_bytes()).await?;
        stream.flush().await?;
        let mut response = Vec::new();
        if let Err(error) = stream.read_to_end(&mut response).await
            && (response.is_empty() || error.kind() != ErrorKind::UnexpectedEof)
        {
            return Err(error);
        }
        let response = String::from_utf8(response).map_err(std::io::Error::other)?;
        let (headers, body) = response
            .split_once("\r\n\r\n")
            .ok_or_else(|| std::io::Error::other("no complete HTTP response"))?;
        let code = headers.split_whitespace().nth(1).unwrap().parse().unwrap();
        Ok((code, headers.to_owned(), body.to_owned()))
    })
    .await
    .map_err(std::io::Error::other)?
}

fn event(id: &str, tag: &str, time: &str, value: &str) -> Json {
    json!({
        "tag": tag, "event_id": id, "event_time": { "unix_nanos": time, "precision": 9 },
        "value": { "type": "unsigned", "value": value },
        "quality": { "class": "good" },
    })
}

#[test]
fn segmented_wal_https_keeps_the_same_receipts_authorization_and_backup_cut() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let state = root.join("state");
    let init = Engine::initialize;
    let mut engine = init(&state, Limits::default()).unwrap();
    for (source, tag) in [(SourceId(1), TagId(8)), (SourceId(2), TagId(9))] {
        engine.register_source(source, 1).unwrap();
        engine
            .register_tag(TagDefinition {
                id: tag,
                source,
                kind: ValueKind::Unsigned,
            })
            .unwrap();
    }
    drop(engine);

    let foreign_ca = ca();
    let ca = ca();
    let (certificate, key) = leaf(&ca, "localhost", ExtendedKeyUsagePurpose::ServerAuth);
    let collector = leaf(&ca, "collector", ExtendedKeyUsagePurpose::ClientAuth);
    let editor = leaf(&ca, "editor", ExtendedKeyUsagePurpose::ClientAuth);
    let reader = leaf(&ca, "reader", ExtendedKeyUsagePurpose::ClientAuth);
    let monitor = leaf(&ca, "operator", ExtendedKeyUsagePurpose::ClientAuth);
    let tag_admin = leaf(&ca, "tag-admin", ExtendedKeyUsagePurpose::ClientAuth);
    let operator = leaf(&ca, "backup", ExtendedKeyUsagePurpose::ClientAuth);
    let second_reader = leaf(&ca, "second-reader", ExtendedKeyUsagePurpose::ClientAuth);
    let unregistered = leaf(&ca, "unregistered", ExtendedKeyUsagePurpose::ClientAuth);
    let foreign = leaf(&foreign_ca, "foreign", ExtendedKeyUsagePurpose::ClientAuth);
    let fingerprint = |leaf: &Certificate| format!("{:x}", Sha256::digest(leaf.der()));
    fs::write(root.join("server.pem"), certificate.pem()).unwrap();
    fs::write(root.join("key.pem"), key.serialize_pem()).unwrap();
    fs::write(root.join("ca.pem"), ca.pem()).unwrap();
    fs::create_dir(root.join("backups")).unwrap();
    let config = root.join("config.json");
    fs::write(&config, json!({
        "listen": "127.0.0.1:0",
        "ingest_group_window_ms": 10,
        "backup_directory": "backups",
        "server_certificate": "server.pem", "server_key": "key.pem", "client_ca": "ca.pem",
        "clients": [
            {"certificate_sha256":fingerprint(&editor.0),"permission":{"role":"history_editor","source":"1"}},
            {"certificate_sha256": fingerprint(&collector.0), "permission":{"role":"collector", "source":"1"}},
            {"certificate_sha256": fingerprint(&reader.0), "permission":{"role":"reader", "tags":["8"]}},
            {"certificate_sha256": fingerprint(&monitor.0), "permission":{"role":"operator"}},
            {"certificate_sha256": fingerprint(&tag_admin.0), "permission":{"role":"tag_admin"}},
            {"certificate_sha256": fingerprint(&second_reader.0), "permission":{"role":"reader", "tags":["8"]}},
            {"certificate_sha256": fingerprint(&operator.0), "permission":{"role":"backup"}},
        ],
    }).to_string()).unwrap();
    let collector = client(&ca, Some(&collector));
    let actor = fingerprint(&editor.0);
    let editor = client(&ca, Some(&editor));
    let reader = client(&ca, Some(&reader));
    let monitor = client(&ca, Some(&monitor));
    let tag_admin = client(&ca, Some(&tag_admin));
    let second_reader = client(&ca, Some(&second_reader));
    let operator = client(&ca, Some(&operator));
    let unregistered = client(&ca, Some(&unregistered));
    let foreign = client(&ca, Some(&foreign));
    let no_identity = client(&ca, None);
    let checked = Command::new(env!("CARGO_BIN_EXE_rustyhistorian"))
        .arg("check-config")
        .arg(&config)
        .output()
        .unwrap();
    assert!(checked.status.success());
    let summary: Json = serde_json::from_slice(&checked.stdout).unwrap();
    assert_eq!(summary["backup_enabled"], true);
    assert_eq!(summary["clients"], 7);
    assert_eq!(summary["ingest_group_window_ms"], 10);
    assert!(summary.get("server_key").is_none());
    assert!(summary.get("backup_directory").is_none());
    let backend = "native";
    assert_eq!(summary["new_store_default"], "native");
    assert!(summary["expected_backend"].is_null());
    let mut guarded: Json = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    for (period, valid) in [
        (json!({"retention_months":1}), true),
        (json!({"retention_years":10}), true),
        (json!({"retention_seconds":60}), true),
        (json!({"retention_years":0}), false),
        (json!({"retention_months":1,"retention_years":10}), false),
    ] {
        let mut candidate = guarded.clone();
        for (k, v) in period.as_object().unwrap() {
            candidate[k] = v.clone();
        }
        let path = root.join("retention-check.json");
        fs::write(&path, candidate.to_string()).unwrap();
        let checked = Command::new(env!("CARGO_BIN_EXE_rustyhistorian"))
            .arg("check-config")
            .arg(path)
            .output()
            .unwrap();
        assert_eq!(checked.status.success(), valid);
        if valid {
            let response: Json = serde_json::from_slice(&checked.stdout).unwrap();
            for (k, v) in period.as_object().unwrap() {
                assert_eq!(response[k], *v);
            }
        }
    }
    guarded["expected_backend"] = json!("native");
    let mismatch = root.join("mismatch.json");
    fs::write(&mismatch, guarded.to_string()).unwrap();
    let rejected = Command::new(env!("CARGO_BIN_EXE_rustyhistorian"))
        .arg("serve")
        .arg(&state)
        .arg(&mismatch)
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(rejected.stdout.is_empty());
    let (server, address) = start(&state, &config, backend);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        assert!(request(&no_identity, address, "/v2/health", None).await.is_err());
        assert!(request(&unregistered, address, "/v2/health", None).await.is_err());
        assert!(request(&foreign, address, "/v2/health", None).await.is_err());
        assert_eq!(request(&reader, address, "/v2/health", None).await.unwrap().0, 200);
        assert_eq!(read_response(&reader, address, "/admin", None).await.unwrap().0, 403);
        assert_eq!(read_response(&collector, address, "/admin", None).await.unwrap().0, 403);
        let (status, _, page) = read_response(&operator, address, "/admin", None).await.unwrap();
        assert_eq!(status, 200);
        assert!(page.contains(r#"data-view="backup""#));
        assert_eq!(read_response(&operator, address, "/admin/view.js", None).await.unwrap().0, 200);
        assert_eq!(request(&operator, address, "/v2/operations/status", None).await.unwrap().0, 403);
        let (status, headers, page) = read_response(&monitor, address, "/admin", None).await.unwrap();
        assert_eq!(status, 200);
        assert!(headers.contains("content-security-policy:"));
        assert!(headers.contains("frame-ancestors 'none'"));
        assert!(headers.contains("cache-control: no-store"));
        assert!(page.contains(r#"data-view="operations""#));
        assert!(page.contains(r#"id="measurement-backend""#));
        let (status, _, page) = read_response(&tag_admin, address, "/admin", None).await.unwrap();
        assert_eq!(status, 200);
        assert!(page.contains(r#"data-view="registry""#));
        let (status, headers, _) = read_response(&tag_admin, address, "/admin/view.js", None).await.unwrap();
        assert_eq!(status, 200);
        assert!(headers.contains("content-type: text/javascript"));

        let tags = "/v2/admin/tags";
        let tag = "9007199254740993";
        let create = json!({"operation":"create","tag":tag,"source":"1","kind":"signed",
            "metadata":{"name":"feed-pump","description":"Synthetic test tag","engineering_unit":"rpm"}});
        assert_eq!(request(&reader, address, tags, Some(&create)).await.unwrap().0, 403);
        assert_eq!(request(&monitor, address, tags, Some(&create)).await.unwrap().0, 403);
        let (status, revision) = request(&tag_admin, address, tags, Some(&create)).await.unwrap();
        assert_eq!(status, 201);
        assert_eq!(revision["definition"]["id"], tag);
        assert_eq!(revision["revision"], "1");
        let update = json!({"operation":"update","tag":tag,"expected_revision":"1",
            "metadata":{"name":"feed-pump-west","engineering_unit":"rpm"}});
        assert_eq!(request(&tag_admin, address, tags, Some(&update)).await.unwrap().1["revision"], "2");
        assert_eq!(request(&tag_admin, address, tags, Some(&update)).await.unwrap().1["code"], "tag_revision_conflict");
        let find = json!({"operation":"search","contains":"feed-pump-west","max_rows":10});
        let (_, found) = request(&tag_admin, address, tags, Some(&find)).await.unwrap();
        assert_eq!(found["tags"][0]["definition"]["id"], tag);
        let previous = json!({"operation":"read","tag":tag,"revision":"1"});
        let (_, prior) = request(&tag_admin, address, tags, Some(&previous)).await.unwrap();
        assert_eq!(prior["metadata"]["name"], "feed-pump");
        let retire = json!({"operation":"retire","tag":tag,"expected_revision":"2"});
        let (_, retired) = request(&tag_admin, address, tags, Some(&retire)).await.unwrap();
        assert_eq!(retired["revision"], "3");
        assert_eq!(retired["retired"], true);

        let batch = json!({"source":"1", "epoch":"1", "events":[
            event("first", "8", "4", "18446744073709551615"), event("second", "8", "5", "1")
        ]});
        let ingest = "/v2/ingest";
        assert_eq!(request(&reader, address, ingest, Some(&batch)).await.unwrap().0, 403);
        assert_eq!(request(&tag_admin, address, ingest, Some(&batch)).await.unwrap().0, 403);
        let wrong_source = json!({"source":"2", "epoch":"1", "events":[event("unauthorized", "9", "4", "0")]});
        assert_eq!(request(&collector, address, ingest, Some(&wrong_source)).await.unwrap().0, 403);
        let (status, received) = request(&collector, address, ingest, Some(&batch)).await.unwrap();
        assert_eq!(status, 200);
        assert_eq!(received["receipts"][0]["position"]["sequence"], "1");
        assert_eq!(received["receipts"][0]["replayed"], false);
        let backup = "/v2/operations/backup";
        let backup_request = json!({"name":"first-cut"});
        assert_eq!(request(&reader, address, backup, Some(&backup_request)).await.unwrap().0, 403);
        assert_eq!(request(&operator, address, ingest, Some(&batch)).await.unwrap().0, 403);
        assert_eq!(request(&operator, address, backup, Some(&json!({"name":"first_cut"}))).await.unwrap().0, 400);
        let (status, saved) = request(&operator, address, backup, Some(&backup_request)).await.unwrap();
        assert_eq!(status, 201);
        assert_eq!(saved["committed_sequence"], "1");
        assert_eq!(request(&operator, address, backup, Some(&backup_request)).await.unwrap().0, 409);
        let restored = root.join("restored");
        Engine::restore(&root.join("backups/backup-first-cut"), &restored, Limits::default()).unwrap();
        let restored = Engine::open(&restored, Limits::default()).unwrap();
        assert_eq!(restored.backend(),rustyhistorian::MeasurementBackend::Native);
        assert_eq!(restored.event(SourceId(1), 1, "first").unwrap().unwrap().event.value, Some(Value::Unsigned(u64::MAX)));
        let (_, replay) = request(&collector, address, ingest, Some(&batch)).await.unwrap();
        assert_eq!(replay["receipts"][0]["replayed"], true);
        assert_eq!(replay["receipts"][0]["received_ns"], received["receipts"][0]["received_ns"]);

        let monitor_path = "/v2/operations/status";
        assert_eq!(request(&reader, address, monitor_path, None).await.unwrap().0, 403);
        assert_eq!(request(&operator, address, monitor_path, None).await.unwrap().0, 403);
        assert_eq!(request(&monitor, address, ingest, Some(&batch)).await.unwrap().0, 403);
        let (status, metrics) = request(&monitor, address, monitor_path, None).await.unwrap();
        assert_eq!(status, 200);
        assert_eq!(metrics["storage"]["backend"], backend);
        assert!(metrics["configuration"]["retention_months"].is_null());
        assert_eq!(metrics["storage"]["recovery_reserve_bytes"], "268435456");
        assert!(metrics["storage"]["available_bytes"].as_str().unwrap().parse::<u64>().unwrap()>0);
        assert_eq!(metrics["storage"]["low_space"],false);
        assert_eq!(metrics["load"]["queued_ingest_batches"], 0);
        assert_eq!(metrics["load"]["max_engine_waiters"], 2);
        assert_eq!(metrics["load"]["max_engine_jobs"], 4);
        assert_eq!(metrics["load"]["waiting_engine_jobs"], 0);
        assert_eq!(metrics["load"]["direct_ingest_waits"], "0");
        assert_eq!(metrics["load"]["direct_ingest_timeouts"], "0");
        assert_eq!(metrics["load"]["waited_engine_jobs"], "0");
        assert_eq!(metrics["load"]["engine_wait_timeouts"], "0");
        assert_eq!(metrics["load"]["busy_responses"], "0");
        assert_eq!(
            metrics["load"]["busy_by_limit"],
            json!({"engine_jobs":"0", "history_jobs":"0", "backup_jobs":"0", "ingest_buffers":"0", "ingest_queue":"0"})
        );
        assert!(metrics["ingest"]["last_ingest_us"].is_string());
        let wal = &metrics["storage"]["native_wal"];
            assert_eq!(wal["requires_recovery"], false);
            assert!(wal["bytes"].as_str().unwrap().parse::<u64>().unwrap() > 0);
            assert!(wal["limit_bytes"].is_string());
        assert_eq!(metrics["storage"]["committed_sequence"], "1");
        assert_eq!(metrics["storage"]["live_rows"], "2");
        assert_eq!(metrics["ingest"]["new_observations"], "2");
        assert_eq!(metrics["ingest"]["replayed_observations"], "2");
        assert_eq!(metrics["maintenance"]["compactions"], "0");
        assert_eq!(metrics["maintenance"]["compacted_observations"], "0");
        assert_eq!(metrics["maintenance"]["compacted_input_segments"], "0");
        assert!(metrics["storage"]["journal_file_bytes"].as_str().unwrap().parse::<u64>().unwrap() > 0);
        assert_eq!(metrics["load"]["max_history_jobs"], 2);
        assert_eq!(metrics["load"]["active_history_jobs"], 0);

        let history = "/v2/history/query";
        let mut query = json!({"mode":"raw", "tag":"8", "range":{"start_ns":"0"}, "max_rows":1});
        let mut oversized = query.clone();
        oversized["after"] = json!("a".repeat(17_000));
        assert_eq!(request(&reader, address, history, Some(&oversized)).await.unwrap().0, 413);
        assert_eq!(request(&collector, address, history, Some(&query)).await.unwrap().0, 403);
        let mut denied = query.clone();
        denied["tag"] = json!("9");
        assert_eq!(request(&reader, address, history, Some(&denied)).await.unwrap().0, 403);
        denied["tag"] = json!(8);
        assert_eq!(request(&reader, address, history, Some(&denied)).await.unwrap().0, 400);
        let (status, page) = request(&reader, address, history, Some(&query)).await.unwrap();
        assert_eq!(status, 200);
        assert_eq!(page["rows"][0]["event"]["value"]["value"], "18446744073709551615");

        let late = json!({"source":"1","epoch":"1","events":[event("late", "8", "1", "0")]});
        assert_eq!(request(&collector, address, ingest, Some(&late)).await.unwrap().0, 200);
        assert!(page["next"].is_string());
        query["after"] = page["next"].clone();
        assert_eq!(request(&second_reader, address, history, Some(&query)).await.unwrap().0, 400);
        let (_, page) = request(&reader, address, history, Some(&query)).await.unwrap();
        assert_eq!(page["rows"][0]["event"]["event_id"], "second");
        assert!(page["next"].is_null());

        let query = json!({"mode":"aggregate","tag":"8","range":{"start_ns":"0","end_ns":"6"},"max_samples":10});
        let (status, stats) = request(&reader, address, history, Some(&query)).await.unwrap();
        assert_eq!(status, 200);
        assert_eq!(stats["eligible"], 3);
        assert_eq!(stats["minimum"]["event"]["event_id"], "late");
        let guard_path="/v2/history/frontier";
        assert_eq!(request(&reader,address,guard_path,None).await.unwrap().0,403);
        let (status,guard)=request(&editor,address,guard_path,None).await.unwrap();
        assert_eq!(status,200);
        assert_eq!(guard["expected_sequence"],"2");
        let change=json!({"operation":"correct","batch":{"source":"1","epoch":"1","events":[event("fix","8","4","5")]},"expected_sequence":"2","reason":"calibration"});
        let path="/v2/history/write";
        assert_eq!(request(&collector,address,path,Some(&change)).await.unwrap().0,403);
        assert_eq!(request(&editor,address,path,Some(&change)).await.unwrap().0,200);
        let mut read=json!({"mode":"raw","tag":"8","range":{"start_ns":"4","end_ns":"5"},"max_rows":1});
        let (_,effective)=request(&reader,address,history,Some(&read)).await.unwrap();
        assert_eq!(effective["rows"][0]["event"]["value"]["value"],"5");
        assert_eq!(effective["rows"][0]["operation"]["actor"],actor);
        read["version"]=json!("original");
        let (_,original)=request(&reader,address,history,Some(&read)).await.unwrap();
        assert_eq!(original["rows"][0]["event"]["value"]["value"],"18446744073709551615");
        let mut many=json!({"mode":"multi_raw","tags":["8","9"],"range":{"start_ns":"4","end_ns":"5"},"max_rows_per_tag":1,"version":"original"});
        assert_eq!(request(&reader,address,history,Some(&many)).await.unwrap().0,403);
        many["tags"]=json!(["8"]);
        let (status,result)=request(&reader,address,history,Some(&many)).await.unwrap();
        assert_eq!(status,200);
        assert_eq!(result["series"][0],original["rows"]);
        let compare=json!({"mode":"compare","tag":"8","range":{"start_ns":"4","end_ns":"5"},"max_rows":8});
        let (status,views)=request(&reader,address,history,Some(&compare)).await.unwrap();
        assert_eq!(status,200);
        assert_eq!(views["original"],original["rows"]);
        assert_eq!(views["latest"],effective["rows"]);
        assert_eq!(request(&editor,address,history,Some(&compare)).await.unwrap().0,403);
        assert_eq!(read_response(&editor,address,"/history",None).await.unwrap().0,403);
        let (status,headers,html)=read_response(&reader,address,"/history",None).await.unwrap();
        assert_eq!(status,200);
        assert!(headers.contains("frame-ancestors 'none'") && headers.contains("cache-control: no-store"));
        assert!(html.contains("history-query"));
        assert_eq!(read_response(&reader,address,"/history/view.js",None).await.unwrap().0,200);
        assert_eq!(read_response(&collector,address,"/history/style.css",None).await.unwrap().0,403);
        let weighted=json!({"mode":"time_weighted","tag":"8","range":{"start_ns":"4","end_ns":"5"},"max_hold_ns":"1","max_samples":1});
        let (status,result)=request(&reader,address,history,Some(&weighted)).await.unwrap();
        assert_eq!(status,200);
        assert_eq!(result["average"],5.0);
        assert_eq!(result["covered_ns"],"1");
        assert_eq!(result["invalid_ns"],"0");
        assert_eq!(result["missing_ns"],"0");
        let mut interp=json!({"mode":"interpolated","tag":"8","at_ns":"4","max_gap_ns":"1","max_samples":8,"version":"original"});
        let (status,result)=request(&reader,address,history,Some(&interp)).await.unwrap();
        assert_eq!(status,200);
        assert_eq!(result["observed"]["event"]["value"]["value"],"18446744073709551615");
        interp["tag"]=json!("9");
        assert_eq!(request(&reader,address,history,Some(&interp)).await.unwrap().0,403);
    });
    disconnected_collector(root, &runtime, &collector, &reader, address);
    #[cfg(target_os = "linux")]
    server.graceful_stop();
    #[cfg(not(target_os = "linux"))]
    drop(server);
    let reopened = Engine::open(&state, Limits::default()).unwrap();
    let restored = reopened.event(SourceId(1), 1, "first").unwrap().unwrap();
    assert_eq!(restored.event.value, Some(Value::Unsigned(u64::MAX)));
    let sent = reopened.event(SourceId(1), 1, "offline").unwrap().unwrap();
    assert_eq!(sent.event.value, Some(Value::Unsigned(u64::MAX)));
    assert_eq!(sent.event.event_time.unix_nanos, 9_007_199_254_740_999);
}

#[cfg(windows)]
#[test]
fn windows_service_entry_reports_an_unavailable_service_dispatcher() {
    let directory = tempfile::tempdir().unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_rustyhistorian"))
        .arg("windows-service")
        .arg(directory.path())
        .arg(directory.path().join("config.json"))
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("could not enter the RustyHistorian service dispatcher")
    );
}

fn disconnected_collector(
    root: &Path,
    runtime: &tokio::runtime::Runtime,
    collector: &TlsConnector,
    reader: &TlsConnector,
    addr: SocketAddr,
) {
    use rustyhistorian::{
        Batch, Error, NewEvent, Quality, QualityClass, SourceTime, outbox::Outbox,
    };
    let path = root.join("sender");
    let mut sender = Outbox::create(&path, 8192).unwrap();
    sender
        .enqueue(&Batch {
            source: SourceId(1),
            epoch: 1,
            events: vec![NewEvent {
                tag: TagId(8),
                event_id: "offline".into(),
                value: Some(Value::Unsigned(u64::MAX)),
                quality: Quality {
                    class: QualityClass::Good,
                    original: None,
                },
                event_time: SourceTime {
                    unix_nanos: 9_007_199_254_740_999,
                    precision: 9,
                    offset_minutes: Some(-60),
                },
            }],
        })
        .unwrap();
    let transmit = |client: &TlsConnector, body: &[u8]| {
        let payload: Json = serde_json::from_slice(body).unwrap();
        assert_eq!(
            payload["events"][0]["event_time"]["unix_nanos"],
            "9007199254740999"
        );
        assert_eq!(
            payload["events"][0]["value"]["value"],
            "18446744073709551615"
        );
        let (code, _, body) = runtime
            .block_on(read_response(client, addr, "/v2/ingest", Some(&payload)))
            .unwrap();
        Ok((code, body.into_bytes()))
    };
    assert!(matches!(
        sender.forward_v2(|b| transmit(reader, b)),
        Err(Error::DeliveryStatus(403))
    ));
    let mut receipt = Json::Null;
    // Simulate losing a valid reply after the server committed.
    assert!(
        sender
            .forward_v2(|b| {
                let (code, body) = transmit(collector, b)?;
                assert_eq!(code, 200);
                receipt = serde_json::from_slice::<Json>(&body).unwrap()["receipts"][0].clone();
                assert_eq!(receipt["replayed"], false);
                Err(Error::Invalid("connection lost after commit"))
            })
            .is_err()
    );
    drop(sender);
    let mut sender = Outbox::open(&path, 8192).unwrap();
    for body in [
        json!({"receipts":[]}),
        json!({"receipts":[receipt.clone()], "extra":true}),
    ] {
        assert!(
            sender
                .forward_v2(|_| Ok((200, body.to_string().into_bytes())))
                .is_err()
        );
    }
    assert_eq!(sender.pending(), 1);
    assert!(
        sender
            .forward_v2(|b| {
                let (code, body) = transmit(collector, b)?;
                receipt["replayed"] = json!(true);
                assert_eq!(
                    serde_json::from_slice::<Json>(&body).unwrap()["receipts"][0],
                    receipt
                );
                Ok((code, body))
            })
            .unwrap()
    );
    assert_eq!(sender.pending(), 0);
    assert!(!sender.forward_v2(|_| panic!("sent empty queue")).unwrap());
}
