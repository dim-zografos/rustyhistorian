// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

mod config;
mod console;
mod ingest;
mod maintenance;
mod operations;
mod retention;
mod tags;
mod wire;

use std::{
    collections::HashMap,
    error::Error as StdError,
    future::Future,
    io::{self, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::Ordering::Relaxed},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, FromRequest, Request, State, rejection::JsonRejection},
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use hyper::server::conn::http1;
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use rustls::crypto::SecureRandom;
use rustyhistorian::{Engine, Error, Limits, QueryControl, RawCursor, profile};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{Semaphore, mpsc, watch},
    task::JoinSet,
    time::{timeout, timeout_at},
};

use self::{
    config::{ConfigSummary, Principal, Settings},
    operations::Diagnostics,
    wire::{Query, QueryResponse, WriteRequest, WriteResponse},
};

const MAX_CONNECTIONS: usize = 16;
const MAX_ENGINE_JOBS: usize = 4;
const MAX_ENGINE_WAITERS: usize = 2;
const ENGINE_WAIT: Duration = Duration::from_millis(200);
const MAX_HISTORY_JOBS: usize = 2;
const MAX_INGEST_BUFFERS: usize = 4;
const ARCHIVE_STEPS_PER_TICK: usize = 4;
const MAINTENANCE_INTERVAL: Duration = Duration::from_secs(1);
const COMPACTION_INTERVAL: Duration = Duration::from_secs(5);
const MAX_INGEST_JSON_BYTES: usize = rustyhistorian::ingest_v2::MAX_JSON_BYTES;
const MAX_QUERY_JSON_BYTES: usize = 16 * 1024;
const MAX_BACKUP_JSON_BYTES: usize = 1024;
const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
const CONNECTION_AGE: Duration = Duration::from_secs(60);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const HEADERS_TIMEOUT: Duration = Duration::from_secs(5);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(10);
const CURSOR_LIFETIME: Duration = Duration::from_secs(300);
const MAX_CURSORS: usize = 1024;
const MAX_CURSORS_PER_CLIENT: usize = 64;

#[derive(Clone, Copy)]
pub(crate) enum ServiceStage {
    Recovering,
    Listening(SocketAddr, rustyhistorian::MeasurementBackend),
    Stopping,
}

pub(crate) fn serve(
    root: &Path,
    config: &Path,
    stopping: impl Future<Output = io::Result<()>>,
    mut report: impl FnMut(ServiceStage) -> io::Result<()>,
) -> Result<(), Box<dyn StdError>> {
    let settings = Arc::new(Settings::load(config)?);
    report(ServiceStage::Recovering)?;
    let mut engine = Engine::open(root, Limits::default())?;
    if let Some(retention) = settings.retention {
        engine.advance_retention(retention_cutoff(retention)?)?;
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(MAX_ENGINE_JOBS + 1)
        .enable_all()
        .build()?;
    runtime.block_on(listen(engine, settings, stopping, report))?;
    Ok(())
}

pub(crate) fn check_config(path: &Path) -> Result<impl Serialize, Box<dyn StdError>> {
    Ok(Settings::load(path)?.summary())
}

async fn listen(
    engine: Engine,
    settings: Arc<Settings>,
    stopping: impl Future<Output = io::Result<()>>,
    mut report: impl FnMut(ServiceStage) -> io::Result<()>,
) -> io::Result<()> {
    let listener = TcpListener::bind(settings.listen).await?;
    let (queue, receiver) = if settings.ingest_group_window.is_zero() {
        (None, None)
    } else {
        let (sender, receiver) = mpsc::channel(MAX_INGEST_BUFFERS);
        (Some((sender, settings.ingest_group_window)), Some(receiver))
    };
    let backend = engine.backend();
    let api = Arc::new(Api::new(engine, &settings, queue));
    let router = routes(Arc::clone(&api));
    tokio::pin!(stopping);
    let (shutdown, shutdown_rx) = watch::channel(false);
    let mut connections = JoinSet::new();
    report(ServiceStage::Listening(listener.local_addr()?, backend))?;
    let ingest_worker =
        receiver.map(|receiver| tokio::spawn(ingest::run(receiver, Arc::downgrade(&api))));
    let maintenance = tokio::spawn(maintain_in_background(
        api,
        settings.archive_interval,
        settings.retention,
        shutdown_rx.clone(),
    ));

    let result = loop {
        tokio::select! {
            biased;
            result = &mut stopping => break result,
            _ = connections.join_next(), if !connections.is_empty() => {}
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) if connections.len() < MAX_CONNECTIONS => {
                    connections.spawn(serve_connection(
                        stream,
                        Arc::clone(&settings),
                        router.clone(),
                        shutdown_rx.clone(),
                    ));
                }
                Ok(_) => {}
                Err(error) if matches!(error.kind(), io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted) => {}
                Err(error) => break Err(error),
            }
        }
    };

    drop(listener);
    let stopping_status = report(ServiceStage::Stopping);
    let _ = shutdown.send(true);
    let _ = timeout(SHUTDOWN_TIMEOUT, async {
        while connections.join_next().await.is_some() {}
    })
    .await;
    connections.shutdown().await;
    let maintained = maintenance.await.map_err(io::Error::other);
    drop(router);
    let committed = match ingest_worker {
        Some(worker) => worker.await.map_err(io::Error::other),
        None => Ok(()),
    };
    result.and(stopping_status).and(maintained).and(committed)
}

async fn serve_connection(
    stream: TcpStream,
    settings: Arc<Settings>,
    router: Router,
    mut shutdown: watch::Receiver<bool>,
) {
    let handshake = profile::span("https_handshake");
    let Ok(Ok(stream)) = timeout(HANDSHAKE_TIMEOUT, settings.acceptor.accept(stream)).await else {
        return;
    };
    drop(handshake);
    let Some(certificate) = stream
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|chain| chain.first())
    else {
        return;
    };
    let fingerprint = format!("{:x}", Sha256::digest(certificate));
    let Some(principal) = settings.clients.get(&fingerprint) else {
        return;
    };
    let service = TowerToHyperService::new(router.layer(Extension(Arc::clone(principal))));
    let connection = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADERS_TIMEOUT)
        .max_buf_size(16 * 1024)
        .max_headers(32)
        .serve_connection(TokioIo::new(stream), service);
    tokio::pin!(connection);
    tokio::select! {
        _ = &mut connection => return,
        _ = shutdown.changed() => {},
        _ = tokio::time::sleep(CONNECTION_AGE) => {},
    }
    connection.as_mut().graceful_shutdown();
    let _ = timeout(SHUTDOWN_TIMEOUT, connection).await;
}

fn routes(state: Arc<Api>) -> Router {
    Router::new()
        .route("/history", get(console::history_page))
        .route("/history/style.css", get(console::history_css))
        .route("/history/view.js", get(console::history_js))
        .route("/v2/history/frontier", get(history_frontier))
        .route("/admin", get(console::page))
        .route("/admin/style.css", get(console::stylesheet))
        .route("/admin/view.js", get(console::script))
        .route(
            "/v2/health",
            get(|| async { Json(serde_json::json!({"status":"ready"})) }),
        )
        .route(
            "/v2/ingest",
            post(write).layer(DefaultBodyLimit::max(MAX_INGEST_JSON_BYTES)),
        )
        .route(
            "/v2/ingest/live",
            post(write_live).layer(DefaultBodyLimit::max(128 * 1024)),
        )
        .route(
            "/v2/history/write",
            post(edit_history).layer(DefaultBodyLimit::max(MAX_INGEST_JSON_BYTES)),
        )
        .route(
            "/v2/history/query",
            post(query).layer(DefaultBodyLimit::max(MAX_QUERY_JSON_BYTES)),
        )
        .route(
            "/v2/admin/tags",
            post(tags::administer).layer(DefaultBodyLimit::max(MAX_QUERY_JSON_BYTES)),
        )
        .route(
            "/v2/operations/backup",
            post(backup).layer(DefaultBodyLimit::max(MAX_BACKUP_JSON_BYTES)),
        )
        .route("/v2/operations/status", get(operations::status))
        .fallback(|| async { ApiError::new(StatusCode::NOT_FOUND, "not_found") })
        .method_not_allowed_fallback(|| async {
            ApiError::new(StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed")
        })
        .layer(middleware::map_response(
            |mut response: Response| async move {
                response
                    .headers_mut()
                    .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
                response
            },
        ))
        .with_state(state)
}

struct Api {
    jobs: Arc<Semaphore>,
    waiters: Semaphore,
    history_jobs: Arc<Semaphore>,
    ingest_buffers: Arc<Semaphore>,
    direct_writer: Arc<Semaphore>,
    ingest_queue: Option<(mpsc::Sender<ingest::Pending>, Duration)>,
    backup_job: Arc<Semaphore>,
    backup_directory: Option<PathBuf>,
    query_timeout: Duration,
    configuration: ConfigSummary,
    diagnostics: Diagnostics,
    engine: Mutex<Engine>,
    cursors: Mutex<Cursors>,
}

impl Api {
    fn new(
        engine: Engine,
        settings: &Settings,
        ingest_queue: Option<(mpsc::Sender<ingest::Pending>, Duration)>,
    ) -> Self {
        Self {
            jobs: Arc::new(Semaphore::new(MAX_ENGINE_JOBS)),
            waiters: Semaphore::new(MAX_ENGINE_WAITERS),
            history_jobs: Arc::new(Semaphore::new(MAX_HISTORY_JOBS)),
            ingest_buffers: Arc::new(Semaphore::new(MAX_INGEST_BUFFERS)),
            direct_writer: Arc::new(Semaphore::new(1)),
            ingest_queue,
            backup_job: Arc::new(Semaphore::new(1)),
            backup_directory: settings.backup_directory.clone(),
            query_timeout: settings.query_timeout,
            configuration: settings.summary(),
            diagnostics: Diagnostics::new(),
            engine: Mutex::new(engine),
            cursors: Mutex::new(Cursors {
                random: settings.random,
                entries: HashMap::new(),
            }),
        }
    }

    fn with_engine<T>(
        &self,
        action: impl FnOnce(&mut Engine) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let wait = profile::span("https_store_wait");
        let mut engine = self
            .engine
            .lock()
            .map_err(|_| Error::Integrity("engine owner failed"))?;
        drop(wait);
        let _occupied = profile::span("https_store_occupied");
        action(&mut engine)
    }

    fn query_snapshot<T>(
        &self,
        control: &QueryControl,
        capture: impl FnOnce(&mut Engine) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let _snapshot = profile::span("https_query_capture");
        control.check()?;
        self.with_engine(|engine| {
            control.check()?;
            capture(engine)
        })
    }

    async fn execute<T: Send + 'static>(
        self: Arc<Self>,
        operation: impl FnOnce(&Self) -> Result<T, ApiError> + Send + 'static,
    ) -> Result<T, ApiError> {
        let permit =
            operations::engine_permit(&self.jobs, &self.waiters, &self.diagnostics.admission)
                .await?;
        let dispatch = profile::span("https_worker_dispatch");
        tokio::task::spawn_blocking(move || {
            drop(dispatch);
            let _permit = permit;
            operation(&self)
        })
        .await
        .map_err(|_| ApiError::UNAVAILABLE)?
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BackupRequest {
    name: String,
}

#[derive(Serialize)]
struct BackupResponse {
    name: String,
    committed_sequence: wire::Decimal<i64>,
    archived_sequence: wire::Decimal<i64>,
    copied_bytes: wire::Decimal<u64>,
}

async fn backup(
    State(api): State<Arc<Api>>,
    Extension(principal): Extension<Arc<Principal>>,
    request: Request,
) -> Result<(StatusCode, Json<BackupResponse>), ApiError> {
    if !principal.can_backup() {
        return Err(ApiError::FORBIDDEN);
    }
    let directory = api
        .backup_directory
        .as_ref()
        .ok_or(ApiError::new(StatusCode::NOT_FOUND, "not_found"))?;
    let Json(BackupRequest { name }) = Json::<BackupRequest>::from_request(request, &()).await?;
    if name.is_empty()
        || name.len() > 64
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_backup_name",
        ));
    }
    let destination = directory.join(format!("backup-{name}"));
    let job = Arc::clone(&api.backup_job)
        .try_acquire_owned()
        .map_err(|_| operations::busy(&api.diagnostics.admission.backup_jobs))?;
    let report = api
        .execute(move |api| {
            let _job = job;
            let plan = api
                .with_engine(|engine| engine.capture_backup(&destination))
                .map_err(|error| match error {
                    Error::Io(ref io) if io.kind() == io::ErrorKind::AlreadyExists => {
                        ApiError::new(StatusCode::CONFLICT, "backup_exists")
                    }
                    other => other.into(),
                })?;
            Ok(plan.complete()?)
        })
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(BackupResponse {
            name,
            committed_sequence: wire::Decimal(report.storage.committed_sequence),
            archived_sequence: wire::Decimal(report.storage.archived_sequence),
            copied_bytes: wire::Decimal(report.copied_bytes),
        }),
    ))
}

async fn maintain_in_background(
    api: Arc<Api>,
    interval: Duration,
    retention: Option<retention::Period>,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut archiving = tokio::time::interval(interval);
    archiving.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut next_maintenance = tokio::time::Instant::now();
    let mut next_compaction = Instant::now() + COMPACTION_INTERVAL;
    let mut retention_error = None;
    let mut archive_error = None;
    while !*shutdown.borrow() {
        tokio::select! {
            biased;
            _ = shutdown.changed() => break,
            _ = tokio::time::sleep_until(next_maintenance) => {
                let started = tokio::time::Instant::now();
                let compact = Instant::now() >= next_compaction;
                if compact {
                    next_compaction = Instant::now() + COMPACTION_INTERVAL;
                }
                let result = maintenance::maintain_files(Arc::clone(&api), retention, compact).await;
                if result.is_err() {
                    api.diagnostics.maintenance_errors.fetch_add(1, Relaxed);
                }
                let finished = tokio::time::Instant::now();
                next_maintenance = if result.is_ok() && retention.is_some() {
                    maintenance::next_tick(started, finished)
                } else {
                    finished + MAINTENANCE_INTERVAL
                };
                report_background_error("maintenance", result.err(), &mut retention_error);
                continue;
            },
            _ = archiving.tick() => {},
        }

        for step in 0..ARCHIVE_STEPS_PER_TICK {
            if *shutdown.borrow() {
                return;
            }
            if step > 0 && tokio::time::Instant::now() >= next_maintenance {
                break;
            }
            let worker = Arc::clone(&api);
            let result = tokio::task::spawn_blocking(move || {
                let _archive = profile::span("archive");
                let plan = if step == 0 {
                    Engine::plan_background_archive
                } else {
                    Engine::plan_archive_backlog
                };
                let Some(plan) = worker.with_engine(|engine| plan(engine))? else {
                    return Ok(false);
                };
                let prepared = plan.prepare()?;
                worker.with_engine(|engine| {
                    let report = engine.publish_archive(prepared)?;
                    worker
                        .diagnostics
                        .archived_observations
                        .fetch_add(report.rows as u64, Relaxed);
                    Ok(())
                })?;
                Ok::<_, Error>(true)
            })
            .await
            .unwrap_or_else(|_| Err(Error::Integrity("archive worker failed unexpectedly")));
            match result {
                Ok(more) => {
                    archive_error = None;
                    if !more {
                        break;
                    }
                }
                Err(error) => {
                    api.diagnostics.archive_errors.fetch_add(1, Relaxed);
                    report_background_error("archive", Some(error), &mut archive_error);
                    break;
                }
            }
        }
    }
}

fn retention_cutoff(retention: retention::Period) -> Result<i64, Error> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|time| i64::try_from(time.as_nanos()).ok())
        .ok_or(Error::Invalid(
            "retention clock is outside the supported range",
        ))?;
    retention.cutoff(now)
}

fn report_background_error(operation: &str, error: Option<Error>, last: &mut Option<String>) {
    let message = error.map(|error| error.to_string());
    if let Some(message) = message.as_ref().filter(|_| *last != message) {
        let _ = writeln!(
            io::stderr().lock(),
            "RustyHistorian background {operation}: {message}"
        );
    }
    *last = message;
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LiveRequest {
    source: wire::Decimal<i64>,
    epoch: wire::Decimal<i64>,
    number: wire::Decimal<i64>,
    event: rustyhistorian::ingest_v2::WireEvent,
    #[serde(default)]
    force: bool,
    #[serde(default)]
    reconnected: bool,
}

async fn write_live(
    State(api): State<Arc<Api>>,
    Extension(principal): Extension<Arc<Principal>>,
    request: Request,
) -> Result<Response, ApiError> {
    let buffer = Arc::clone(&api.ingest_buffers)
        .try_acquire_owned()
        .map_err(|_| operations::busy(&api.diagnostics.admission.ingest_buffers))?;
    let Json(r) = Json::<LiveRequest>::from_request(request, &()).await?;
    if !principal.can_write(r.source.0) {
        return Err(ApiError::FORBIDDEN);
    }
    let sample = rustyhistorian::LiveSample {
        source: rustyhistorian::SourceId(r.source.0),
        epoch: r.epoch.0,
        number: r.number.0,
        event: r.event.into(),
        force: r.force,
        reconnected: r.reconnected,
    };
    let writer = operations::direct_writer(&api.direct_writer, &api.diagnostics.admission).await?;
    api.execute(move |api| {
        let _writer = writer;
        let _buffer = buffer;
        api.with_engine(|engine| {
            let start = Instant::now();
            let result = engine.ingest_live(sample)?;
            let response = match result {
                None => serde_json::json!({"outcome":"filtered"}),
                Some(receipt) => {
                    api.diagnostics.record_commit(1, start.elapsed());
                    api.diagnostics
                        .record_receipts(std::slice::from_ref(&receipt));
                    serde_json::json!({"outcome":if receipt.replayed{"replayed"}else{"stored"},
                        "receipt":rustyhistorian::ingest_v2::WireReceipt::from(receipt)})
                }
            };
            Ok(Json(response).into_response())
        })
        .map_err(ApiError::from)
    })
    .await
}

async fn write(
    State(api): State<Arc<Api>>,
    Extension(principal): Extension<Arc<Principal>>,
    request: Request,
) -> Result<Response, ApiError> {
    let buffer = Arc::clone(&api.ingest_buffers)
        .try_acquire_owned()
        .map_err(|_| operations::busy(&api.diagnostics.admission.ingest_buffers))?;
    let Json(request) = {
        let _decode = profile::span("https_ingest_decode");
        Json::<WriteRequest>::from_request(request, &()).await?
    };
    if !principal.can_write(request.source.0) {
        return Err(ApiError::FORBIDDEN);
    }
    let receipts = if let Some((queue, window)) = &api.ingest_queue {
        ingest::submit(queue, request.into(), *window, buffer, &api).await?
    } else {
        // The store is single-writer. Only its next direct write needs a
        // blocking worker. Keep the token through dispatch and commit, even
        // if the request future is cancelled after dispatch.
        let writer =
            operations::direct_writer(&api.direct_writer, &api.diagnostics.admission).await?;
        api.execute(move |api| {
            let _writer = writer;
            let _buffer = buffer;
            api.with_engine(|engine| {
                let start = Instant::now();
                let receipts = engine.ingest(request.into())?;
                api.diagnostics.record_commit(1, start.elapsed());
                api.diagnostics.record_receipts(&receipts);
                Ok(receipts)
            })
            .map_err(ApiError::from)
        })
        .await?
    };
    let _encode = profile::span("https_ingest_encode");
    Ok(Json(WriteResponse {
        receipts: receipts.into_iter().map(Into::into).collect(),
    })
    .into_response())
}

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum EditRequest {
    ImportOriginal {
        batch: WriteRequest,
    },
    Correct {
        batch: WriteRequest,
        expected_sequence: wire::Decimal<i64>,
        end_ns: Option<wire::Decimal<i64>>,
        reason: String,
    },
}

async fn history_frontier(
    State(api): State<Arc<Api>>,
    Extension(principal): Extension<Arc<Principal>>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if !matches!(principal.permission, config::Permission::HistoryEditor(_)) {
        return Err(ApiError::FORBIDDEN);
    }
    api.execute(|api| {
        let sequence = api.with_engine(|engine| Ok(engine.committed_sequence()))?;
        Ok(Json(
            serde_json::json!({"expected_sequence":wire::Decimal(sequence)}),
        ))
    })
    .await
}

async fn edit_history(
    State(api): State<Arc<Api>>,
    Extension(principal): Extension<Arc<Principal>>,
    request: Request,
) -> Result<Response, ApiError> {
    let buffer = Arc::clone(&api.ingest_buffers)
        .try_acquire_owned()
        .map_err(|_| operations::busy(&api.diagnostics.admission.ingest_buffers))?;
    let Json(edit) = Json::<EditRequest>::from_request(request, &()).await?;
    let (EditRequest::ImportOriginal { batch } | EditRequest::Correct { batch, .. }) = &edit;
    if !principal.can_edit_history(batch.source.0) {
        return Err(ApiError::FORBIDDEN);
    }
    let writer = operations::direct_writer(&api.direct_writer, &api.diagnostics.admission).await?;
    let receipts = api
        .execute(move |api| {
            let _admission = (writer, buffer);
            api.with_engine(|engine| {
                let start = Instant::now();
                let receipts = match edit {
                    EditRequest::ImportOriginal { batch } => engine.import_original(batch.into()),
                    EditRequest::Correct {
                        batch,
                        expected_sequence,
                        end_ns,
                        reason,
                    } => engine.correct(
                        batch.into(),
                        rustyhistorian::Correction {
                            expected_sequence: expected_sequence.0,
                            end_ns: end_ns.map(|n| n.0),
                            actor: principal.fingerprint.clone(),
                            reason,
                        },
                    ),
                }?;
                api.diagnostics.record_commit(1, start.elapsed());
                api.diagnostics.record_receipts(&receipts);
                Ok(receipts)
            })
            .map_err(ApiError::from)
        })
        .await?;
    Ok(Json(WriteResponse {
        receipts: receipts.into_iter().map(Into::into).collect(),
    })
    .into_response())
}

struct CancelQuery(watch::Sender<bool>);

impl Drop for CancelQuery {
    fn drop(&mut self) {
        self.0.send_replace(true);
    }
}

async fn query(
    State(api): State<Arc<Api>>,
    Extension(principal): Extension<Arc<Principal>>,
    payload: Result<Json<Query>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Json(request) = payload?;
    if !request.allowed(&principal) {
        return Err(ApiError::FORBIDDEN);
    }
    let history_job = Arc::clone(&api.history_jobs)
        .try_acquire_owned()
        .map_err(|_| {
            api.diagnostics.queries_failed.fetch_add(1, Relaxed);
            operations::busy(&api.diagnostics.admission.history_jobs)
        })?;
    let deadline = Instant::now() + api.query_timeout;
    let (cancel, cancelled) = watch::channel(false);
    let _cancel_on_drop = CancelQuery(cancel);
    let control = QueryControl::until(deadline, cancelled);
    let execution = Arc::clone(&api).execute(move |api| {
        let _history_job = history_job;
        let _worker = profile::span("https_query_worker");
        control.check()?;
        let result = match request {
            Query::Compare {
                tag,
                range,
                max_rows,
            } => {
                let snapshot = api.query_snapshot(&control, |engine| {
                    engine.comparison_snapshot(rustyhistorian::TagId(tag.0), range.into(), max_rows)
                })?;
                let [original, latest]: [_; 2] = snapshot
                    .execute_with(control.clone())?
                    .try_into()
                    .map_err(|_| ApiError::UNAVAILABLE)?;
                QueryResponse::Comparison {
                    original: original.into_iter().map(Into::into).collect(),
                    latest: latest.into_iter().map(Into::into).collect(),
                }
            }
            Query::MultiRaw {
                tags,
                range,
                version,
                max_rows_per_tag,
            } => {
                if tags.len() > 4 {
                    return Err(Error::Invalid("too many tags").into());
                }
                let tags: Vec<_> = tags
                    .into_iter()
                    .map(|t| rustyhistorian::TagId(t.0))
                    .collect();
                let snapshot = api.query_snapshot(&control, |engine| {
                    engine.multi_raw_snapshot(&tags, range.into(), max_rows_per_tag, version)
                })?;
                let series = snapshot
                    .execute_with(control.clone())?
                    .into_iter()
                    .map(|rows| rows.into_iter().map(Into::into).collect())
                    .collect();
                QueryResponse::Multi { series }
            }
            Query::Raw {
                tag,
                range,
                version,
                max_rows,
                after,
                ..
            } => {
                let after = after
                    .as_deref()
                    .map(|token| {
                        api.cursors
                            .lock()
                            .map_err(|_| ApiError::UNAVAILABLE)?
                            .resolve(token, &principal)
                    })
                    .transpose()?;
                let snapshot = api.query_snapshot(&control, |engine| {
                    engine.page_version_snapshot(
                        rustyhistorian::TagId(tag.0),
                        range.into(),
                        max_rows,
                        after,
                        version,
                    )
                })?;
                let page = snapshot.execute_with(control.clone())?;
                control.check()?;
                let next = page
                    .next
                    .map(|cursor| {
                        api.cursors
                            .lock()
                            .map_err(|_| ApiError::UNAVAILABLE)?
                            .issue(cursor, &principal)
                    })
                    .transpose()?;
                QueryResponse::Page {
                    rows: page.rows.into_iter().map(Into::into).collect(),
                    next,
                }
            }
            Query::First {
                tag,
                range,
                version,
            } => {
                let snapshot = api.query_snapshot(&control, |engine| {
                    engine.endpoint_snapshot(
                        rustyhistorian::TagId(tag.0),
                        range.into(),
                        false,
                        version,
                    )
                })?;
                QueryResponse::Endpoint {
                    observation: snapshot
                        .execute_with(control.clone())?
                        .pop()
                        .map(Into::into),
                }
            }
            Query::Latest {
                tag,
                range,
                version,
            } => {
                let snapshot = api.query_snapshot(&control, |engine| {
                    engine.endpoint_snapshot(
                        rustyhistorian::TagId(tag.0),
                        range.into(),
                        true,
                        version,
                    )
                })?;
                QueryResponse::Endpoint {
                    observation: snapshot
                        .execute_with(control.clone())?
                        .pop()
                        .map(Into::into),
                }
            }
            Query::Interpolated {
                tag,
                at_ns,
                max_gap_ns,
                max_samples,
                version,
            } => {
                let snapshot = api.query_snapshot(&control, |engine| {
                    engine.interpolated_snapshot(
                        rustyhistorian::TagId(tag.0),
                        at_ns.0,
                        max_gap_ns.0,
                        max_samples,
                        version,
                    )
                })?;
                let result = snapshot.execute_with(control.clone())?;
                QueryResponse::Interpolated {
                    at_ns,
                    status: result.status,
                    value: result.value,
                    observed: result.observed.map(Into::into),
                }
            }
            Query::TimeWeighted {
                tag,
                range,
                max_hold_ns,
                max_samples,
                version,
            } => {
                let snapshot = api.query_snapshot(&control, |engine| {
                    engine.time_weighted_snapshot(
                        rustyhistorian::TagId(tag.0),
                        range.into(),
                        max_hold_ns.0,
                        max_samples,
                        version,
                    )
                })?;
                let result = snapshot.execute_with(control.clone())?;
                QueryResponse::TimeWeighted {
                    range,
                    status: result.status,
                    average: result.average,
                    covered_ns: wire::Decimal(result.covered_ns),
                    invalid_ns: wire::Decimal(result.invalid_ns),
                    missing_ns: wire::Decimal(result.missing_ns),
                }
            }
            Query::Intervals {
                tag,
                range,
                width_ns,
                version,
            } => {
                let snapshot = api.query_snapshot(&control, |engine| {
                    engine.interval_snapshot_with(
                        rustyhistorian::TagId(tag.0),
                        range.into(),
                        width_ns.0,
                        version,
                        &control,
                    )
                })?;
                let buckets = snapshot
                    .execute_with(control.clone())?
                    .into_iter()
                    .map(Into::into)
                    .collect();
                QueryResponse::Intervals { buckets }
            }
            Query::Aggregate {
                tag,
                range,
                max_samples,
                version,
                ..
            } => {
                let snapshot = api.query_snapshot(&control, |engine| {
                    engine.aggregate_version_snapshot(
                        rustyhistorian::TagId(tag.0),
                        range.into(),
                        max_samples,
                        version,
                    )
                })?;
                QueryResponse::Aggregate(Box::new(snapshot.execute_with(control.clone())?.into()))
            }
        };
        control.check()?;
        let response = bounded_response(&result)?;
        control.check()?;
        Ok(response)
    });
    let result = timeout_at(deadline.into(), execution)
        .await
        .unwrap_or(Err(ApiError::QUERY_TIMEOUT));
    if result.is_ok() {
        api.diagnostics.queries_ok.fetch_add(1, Relaxed);
    } else {
        api.diagnostics.queries_failed.fetch_add(1, Relaxed);
        if result
            .as_ref()
            .is_err_and(|error| error.code == ApiError::QUERY_TIMEOUT.code)
        {
            api.diagnostics.queries_timed_out.fetch_add(1, Relaxed);
        }
    }
    result
}

fn bounded_response(value: &impl Serialize) -> Result<Response, ApiError> {
    let _encode = profile::span("https_query_encode");
    struct Buffer(Vec<u8>);

    impl Write for Buffer {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            if data.len() > MAX_RESPONSE_BYTES - self.0.len() {
                return Err(io::Error::new(
                    io::ErrorKind::FileTooLarge,
                    "history response exceeds the byte limit",
                ));
            }
            self.0.write(data)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let mut buffer = Buffer(Vec::new());
    serde_json::to_writer(&mut buffer, value).map_err(|error| {
        if error.io_error_kind() == Some(io::ErrorKind::FileTooLarge) {
            ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "response_limit")
        } else {
            ApiError::UNAVAILABLE
        }
    })?;
    Ok((
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        )],
        buffer.0,
    )
        .into_response())
}

struct CursorEntry {
    cursor: RawCursor,
    owner: String,
    expires: Instant,
}

struct Cursors {
    random: &'static dyn SecureRandom,
    entries: HashMap<String, CursorEntry>,
}

impl Cursors {
    fn resolve(&self, token: &str, principal: &Principal) -> Result<RawCursor, ApiError> {
        let invalid = ApiError::new(StatusCode::BAD_REQUEST, "invalid_cursor");
        if token.len() != 32 {
            return Err(invalid);
        }
        self.entries
            .get(token)
            .filter(|entry| entry.owner == principal.fingerprint && entry.expires > Instant::now())
            .map(|entry| entry.cursor)
            .ok_or(invalid)
    }

    fn issue(&mut self, cursor: RawCursor, principal: &Principal) -> Result<String, ApiError> {
        let now = Instant::now();
        self.entries.retain(|_, entry| entry.expires > now);
        let owned = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.owner == principal.fingerprint);
        let oldest = if owned.clone().count() >= MAX_CURSORS_PER_CLIENT {
            owned
                .min_by_key(|(_, entry)| entry.expires)
                .map(|(key, _)| key.clone())
        } else {
            None
        };
        if self.entries.len() >= MAX_CURSORS && oldest.is_none() {
            return Err(ApiError::BUSY);
        }
        let mut bytes = [0; 16];
        self.random
            .fill(&mut bytes)
            .map_err(|_| ApiError::UNAVAILABLE)?;
        let token = format!("{:032x}", u128::from_be_bytes(bytes));
        if self.entries.contains_key(&token) {
            return Err(ApiError::UNAVAILABLE);
        }
        if let Some(oldest) = oldest {
            self.entries.remove(&oldest);
        }
        self.entries.insert(
            token.clone(),
            CursorEntry {
                cursor,
                owner: principal.fingerprint.clone(),
                expires: now + CURSOR_LIFETIME,
            },
        );
        Ok(token)
    }
}

#[derive(Clone, Copy)]
struct ApiError {
    status: StatusCode,
    code: &'static str,
    retained_from_ns: Option<wire::Decimal<i64>>,
}

impl ApiError {
    const FORBIDDEN: Self = Self::new(StatusCode::FORBIDDEN, "forbidden");
    const BUSY: Self = Self::new(StatusCode::SERVICE_UNAVAILABLE, "busy");
    const UNAVAILABLE: Self = Self::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable");
    const QUERY_TIMEOUT: Self = Self::new(StatusCode::GATEWAY_TIMEOUT, "query_timeout");

    const fn new(status: StatusCode, code: &'static str) -> Self {
        Self {
            status,
            code,
            retained_from_ns: None,
        }
    }
}

impl From<Error> for ApiError {
    fn from(error: Error) -> Self {
        match error {
            Error::Invalid(_) => Self::new(StatusCode::BAD_REQUEST, "invalid"),
            Error::UnknownTag(_) | Error::UnknownTagRevision { .. } | Error::UnknownSource(_) => {
                Self::new(StatusCode::NOT_FOUND, "not_found")
            }
            Error::TagNameConflict => Self::new(StatusCode::CONFLICT, "tag_name_conflict"),
            Error::TagRevisionConflict { .. } => {
                Self::new(StatusCode::CONFLICT, "tag_revision_conflict")
            }
            Error::SourceScope(_) => Self::FORBIDDEN,
            Error::TagRetired(_) => Self::new(StatusCode::CONFLICT, "tag_retired"),
            Error::InactiveEpoch => Self::new(StatusCode::CONFLICT, "inactive_epoch"),
            Error::Conflict { .. } => Self::new(StatusCode::CONFLICT, "conflict"),
            Error::OutsideRetention(floor) => Self {
                retained_from_ns: Some(wire::Decimal(floor)),
                ..Self::new(StatusCode::GONE, "outside_retention")
            },
            Error::Capacity(_) => Self::new(StatusCode::UNPROCESSABLE_ENTITY, "capacity"),
            Error::DiskFull => Self::new(StatusCode::SERVICE_UNAVAILABLE, "disk_full"),
            Error::Busy | Error::Locked => Self::BUSY,
            Error::QueryTimeout | Error::QueryCancelled => Self::QUERY_TIMEOUT,
            _ => Self::UNAVAILABLE,
        }
    }
}

impl From<JsonRejection> for ApiError {
    fn from(error: JsonRejection) -> Self {
        match error.status() {
            StatusCode::PAYLOAD_TOO_LARGE => Self::new(StatusCode::PAYLOAD_TOO_LARGE, "body_limit"),
            StatusCode::UNSUPPORTED_MEDIA_TYPE => {
                Self::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "content_type")
            }
            _ => Self::new(StatusCode::BAD_REQUEST, "invalid_json"),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        #[derive(Serialize)]
        struct Body {
            code: &'static str,
            #[serde(skip_serializing_if = "Option::is_none")]
            retained_from_ns: Option<wire::Decimal<i64>>,
        }
        (
            self.status,
            Json(Body {
                code: self.code,
                retained_from_ns: self.retained_from_ns,
            }),
        )
            .into_response()
    }
}
