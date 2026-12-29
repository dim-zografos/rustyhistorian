// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{sync::Weak, time::Duration};

use rustyhistorian::{Batch, MAX_INGEST_GROUP_BATCHES, Receipt, profile};
use tokio::{
    sync::{OwnedSemaphorePermit, mpsc, oneshot},
    time::{Instant, timeout_at},
};

use super::{Api, ApiError};

type Reply = Result<Vec<Receipt>, ApiError>;

pub(super) struct Pending {
    batch: Batch,
    deadline: Instant,
    queued: profile::Span,
    reply: oneshot::Sender<Reply>,
    buffer: OwnedSemaphorePermit,
}

pub(super) async fn submit(
    queue: &mpsc::Sender<Pending>,
    batch: Batch,
    window: Duration,
    buffer: OwnedSemaphorePermit,
    api: &Api,
) -> Reply {
    let (reply, result) = oneshot::channel();
    queue
        .try_send(Pending {
            batch,
            deadline: Instant::now() + window,
            queued: profile::span("https_ingest_queue"),
            reply,
            buffer,
        })
        .map_err(|error| match error {
            mpsc::error::TrySendError::Full(_) => {
                super::operations::busy(&api.diagnostics.admission.ingest_queue)
            }
            mpsc::error::TrySendError::Closed(_) => ApiError::UNAVAILABLE,
        })?;
    result.await.map_err(|_| ApiError::UNAVAILABLE)?
}

pub(super) async fn run(mut receiver: mpsc::Receiver<Pending>, api: Weak<Api>) {
    while let Some(first) = receiver.recv().await {
        let queue_wait = profile::span("https_group_coalesce");
        let deadline = first.deadline;
        let mut group = vec![first];
        while group.len() < MAX_INGEST_GROUP_BATCHES {
            let request = match receiver.try_recv() {
                Ok(request) => request,
                Err(mpsc::error::TryRecvError::Disconnected) => break,
                Err(mpsc::error::TryRecvError::Empty) => {
                    let Ok(Some(request)) = timeout_at(deadline, receiver.recv()).await else {
                        break;
                    };
                    request
                }
            };
            group.push(request);
        }
        drop(queue_wait);
        let Some(api) = api.upgrade() else {
            break;
        };
        let size = group.len();
        let (batches, waiters): (Vec<_>, Vec<_>) = group
            .into_iter()
            .map(|request| {
                drop(request.queued);
                (request.batch, (request.reply, request.buffer))
            })
            .unzip();
        let result = api
            .execute(move |api| {
                api.with_engine(|engine| {
                    let started = Instant::now();
                    let results = engine.ingest_group(batches)?;
                    if size > 1 || results.iter().any(Result::is_ok) {
                        api.diagnostics.record_commit(size, started.elapsed());
                    }
                    for receipts in results.iter().filter_map(|result| result.as_ref().ok()) {
                        api.diagnostics.record_receipts(receipts);
                    }
                    Ok(results)
                })
                .map_err(ApiError::from)
            })
            .await;
        match result {
            Ok(results) => {
                for ((reply, _buffer), result) in waiters.into_iter().zip(results) {
                    let _ = reply.send(result.map_err(ApiError::from));
                }
            }
            Err(error) => {
                for (reply, _buffer) in waiters {
                    let _ = reply.send(Err(error));
                }
            }
        }
    }
}
