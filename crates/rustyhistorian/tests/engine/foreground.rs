// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_rustyhistorian");

struct Runtime {
    child: Child,
    input: ChildStdin,
    output: Receiver<Value>,
}

impl Runtime {
    fn start(state: &Path) -> Self {
        let mut child = Command::new(BIN)
            .arg("run")
            .arg(state)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let (sender, output) = mpsc::channel();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        thread::spawn(move || {
            for line in stdout.lines() {
                let Ok(line) = line else { break };
                let message = serde_json::from_str(&line).expect("a JSON line from the runtime");
                if sender.send(message).is_err() {
                    break;
                }
            }
        });
        let instance = Self {
            child,
            input,
            output,
        };
        assert_eq!(instance.receive(), json!({"status":"ready"}));
        instance
    }

    fn receive(&self) -> Value {
        self.output.recv_timeout(Duration::from_secs(10)).unwrap()
    }

    fn request(&mut self, message: &Value) -> Value {
        writeln!(self.input, "{message}").unwrap();
        self.receive()
    }

    fn terminate(&mut self) {
        self.child.kill().unwrap();
        assert!(!self.child.wait().unwrap().success());
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn initialize(state: &Path) {
    let output = Command::new(BIN).arg("init").arg(state).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn native_process_recovers_an_observed_receipt_and_replays_its_identity() {
    let dir = tempfile::tempdir().unwrap();
    initialize(dir.path());
    let mut running = Runtime::start(dir.path());
    assert_eq!(
        running.request(&json!({"op":"register_source","source":1,"epoch":1}))["status"],
        "ok",
    );
    assert_eq!(
        running.request(&json!({"op":"register_tag","tag":{"id":2,"source":1,"kind":"unsigned"}}))
            ["status"],
        "ok"
    );
    let input = json!({
        "tag":2,"event_id":"count-1","event_time":{"unix_nanos":-1,"precision":9},
        "value":{"type":"unsigned","value":u64::MAX},
        "quality":{"class":"good","original":{"scheme":"synthetic","code":192,"mapping_revision":1}},
    });
    let ingest = json!({"op":"ingest","batch":{"source":1,"epoch":1,"events":[input]}});
    let first = running.request(&ingest);
    assert_eq!(first["status"], "ok");
    assert_eq!(first["data"][0]["replayed"], false);
    running.terminate();

    let query = json!({"op":"raw","tag":2,"range":{"start_ns":-1,"end_ns":0},"max_rows":1});
    for _ in 0..2 {
        let mut recovered = Runtime::start(dir.path());
        let result = recovered.request(&query);
        assert_eq!(result["status"], "ok");
        assert_eq!(result["data"].as_array().unwrap().len(), 1);
        assert_eq!(result["data"][0]["event"]["value"]["value"], u64::MAX);
        assert_eq!(result["data"][0]["event"]["event_time"]["unix_nanos"], -1);
        assert_eq!(
            result["data"][0]["event"]["quality"]["original"]["code"],
            192
        );
        assert_eq!(result["data"][0]["position"], first["data"][0]["position"]);
        let latest =
            recovered.request(&json!({"op":"latest","tag":2,"range":{"start_ns":-1,"end_ns":0}}));
        assert_eq!(latest["data"], result["data"][0]);
        let observed =
            recovered.request(&json!({"op":"event","source":1,"epoch":1,"event_id":"count-1"}));
        assert_eq!(observed["data"], result["data"][0]);
        let replay = recovered.request(&ingest);
        assert_eq!(replay["data"][0]["replayed"], true);
        assert_eq!(replay["data"][0]["position"], first["data"][0]["position"]);
        assert_eq!(
            replay["data"][0]["received_ns"],
            first["data"][0]["received_ns"]
        );
        recovered.terminate();
    }
}

#[test]
fn generator_output_is_reproducible_and_uses_the_same_ingest_path() {
    let generate = || {
        Command::new(BIN)
            .args(["simulate", "1701", "50"])
            .output()
            .unwrap()
    };
    let first = generate();
    assert!(first.status.success());
    assert_eq!(generate().stdout, first.stdout);
    let dir = tempfile::tempdir().unwrap();
    initialize(dir.path());
    let mut running = Runtime::start(dir.path());
    let mut receipts = 0;
    let mut retries = 0;
    for request in first
        .stdout
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        let response = running.request(&serde_json::from_slice(request).unwrap());
        assert_eq!(response["status"], "ok", "{response}");
        if let Some(results) = response["data"].as_array() {
            receipts += results.len();
            retries += results
                .iter()
                .filter(|receipt| receipt["replayed"] == true)
                .count();
        }
    }
    assert_eq!(receipts, 50);
    assert!(retries > 0);
    assert_eq!(
        running.request(&json!({"op":"raw","tag":5,"range":{"start_ns":0},"max_rows":100}))["status"],
        "ok",
    );
    running.terminate();
}

#[test]
fn invalid_command_keeps_the_session_usable_and_oversize_framing_closes_it() {
    let dir = tempfile::tempdir().unwrap();
    initialize(dir.path());
    let mut running = Runtime::start(dir.path());
    assert_eq!(
        running.request(&json!({"op":"register_source","source":1,"epoch":1,"extra":42}))["data"]["code"],
        "invalid",
    );
    assert_eq!(
        running.request(&json!({"op":"register_source","source":1,"epoch":1}))["status"],
        "ok",
    );
    running
        .input
        .write_all(&vec![b' '; 8 * 1024 * 1024 + 1])
        .unwrap();
    assert_eq!(running.receive()["data"]["code"], "capacity");
    assert!(
        running
            .output
            .recv_timeout(Duration::from_secs(10))
            .is_err()
    );
}

#[test]
fn init_is_exclusively_native() {
    for (command, backend) in [("init", "native")] {
        let lab = tempfile::tempdir().unwrap();
        let state = lab.path().join("store");
        let result = Command::new(BIN).arg(command).arg(&state).output().unwrap();
        assert!(result.status.success(), "{command}");
        assert_eq!(state.join("wal/commits.rhi").is_file(), backend == "native");
        assert_eq!(
            state.join("forgehistorian.sqlite3").is_file(),
            backend == "sqlite"
        );
        for attempt in ["init", "init-sqlite-reference"] {
            let result = Command::new(BIN).arg(attempt).arg(&state).output().unwrap();
            assert!(!result.status.success());
            let mut store = Runtime::start(&state);
            assert_eq!(
                store.request(&json!({"op":"measurement_backend"}))["data"],
                backend
            );
        }
    }
}

#[test]
fn default_engine_never_replaces_or_falls_back_from_broken_native_state() {
    use rustyhistorian::{Engine, Limits, MeasurementBackend};
    let root = tempfile::tempdir().unwrap();
    let store = Engine::initialize(root.path(), Limits::default()).unwrap();
    assert_eq!(store.backend(), MeasurementBackend::Native);
    assert_eq!(store.journal_stats().unwrap().segments, 1);
    drop(store);
    std::fs::remove_file(root.path().join("wal/commits.rhi")).unwrap();
    assert!(Engine::open(root.path(), Limits::default()).is_err());
    assert!(Engine::initialize(root.path(), Limits::default()).is_err());
    assert!(!root.path().join("forgehistorian.sqlite3").exists());
    assert!(!root.path().join("wal/commits.rhi").exists());
}

#[test]
fn incompatible_mixed_and_interrupted_roots_fail_closed() {
    use rustyhistorian::{Engine, Limits};
    let root = tempfile::tempdir().unwrap();
    let limits = Limits::default();
    let native = root.path().join("nested").join("store");
    drop(Engine::initialize(&native, limits).unwrap());
    assert!(Engine::open(&native.join("catalogue"), limits).is_err());
    let marker = native.join("init.incomplete");
    std::fs::write(&marker, []).unwrap();
    assert!(Engine::open(&native, limits).is_err());
    std::fs::remove_file(marker).unwrap();
    let legacy = root.path().join("legacy");
    std::fs::create_dir(&legacy).unwrap();
    let file = "forgehistorian.sqlite3";
    std::fs::write(legacy.join(file), b"obsolete").unwrap();
    assert!(Engine::open(&legacy, limits).is_err());
    std::fs::copy(legacy.join(file), native.join(file)).unwrap();
    assert!(Engine::open(&native, limits).is_err());
    assert_eq!(std::fs::read(legacy.join(file)).unwrap(), b"obsolete");
}

#[test]
fn archive_profile_separates_registry_and_commit() {
    let dir = tempfile::tempdir().unwrap();
    initialize(dir.path());
    let mut child = Command::new(BIN)
        .arg("run")
        .arg(dir.path())
        .env("RUSTYHISTORIAN_PROFILE", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for message in [
        json!({"op":"register_source","source":1,"epoch":1}),
        json!({"op":"register_tag","tag":{"id":2,"source":1,"kind":"boolean"}}),
        json!({"op":"ingest","batch":{"source":1,"epoch":1,"events":[{
            "tag":2,"event_id":"valve","event_time":{"unix_nanos":1,"precision":9},
            "value":{"type":"boolean","value":true},"quality":{"class":"good"}
        }]}}),
        json!({"op":"flush"}),
    ] {
        writeln!(input, "{message}").unwrap();
    }
    drop(input);
    let output = child.wait_with_output().unwrap();
    let trace = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{trace}");
    let status: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(status.len(), 5);
    assert_eq!(status[4]["data"]["rows"], 1);
    for stage in [
        "archive_register_segments",
        "archive_sqlite_commit",
        "archive_catalogue_commit",
    ] {
        let prefix = format!("rustyhistorian-profile\t{stage}\t");
        let mut spans = trace.lines().filter_map(|line| line.strip_prefix(&prefix));
        assert!(
            spans.next().is_some_and(|ns| ns.parse::<u128>().is_ok()),
            "missing {stage} in {trace}"
        );
        assert_eq!(spans.next(), None);
    }
}

#[test]
fn foreground_distinguishes_import_and_corrected_versions() {
    let dir = tempfile::tempdir().unwrap();
    initialize(dir.path());
    let mut run = Runtime::start(dir.path());
    run.request(&json!({"op":"register_source","source":1,"epoch":1}));
    run.request(&json!({"op":"register_tag","tag":{"id":1,"source":1,"kind":"unsigned"}}));
    let batch = |id: &str, n: u64| json!({"source":1,"epoch":1,"events":[{"tag":1,"event_id":id,"event_time":{"unix_nanos":1,"precision":9},"value":{"type":"unsigned","value":n},"quality":{"class":"good"}}]});
    for id in ["first", "second"] {
        let reply = run.request(&json!({"op":"import_original","batch":batch(id,5)}));
        assert_eq!(reply["data"][0]["replayed"], false);
    }
    let change =
        json!({"op":"correct","batch":batch("fix",6),"expected_sequence":2,"reason":"lab"});
    assert_eq!(run.request(&change)["data"][0]["replayed"], false);
    assert_eq!(run.request(&change)["data"][0]["replayed"], true);
    let mut read = json!({"op":"raw","tag":1,"range":{"start_ns":0},"max_rows":2});
    let effective = run.request(&read);
    assert_eq!(
        effective["data"][0]["operation"]["revision"]["actor"],
        "local-owner"
    );
    assert_eq!(effective["data"][0]["event"]["value"]["value"], 6);
    read["version"] = json!("original");
    assert_eq!(run.request(&read)["data"].as_array().unwrap().len(), 2);
}
