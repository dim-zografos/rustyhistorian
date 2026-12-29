// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

#[cfg(windows)]
mod windows;

use std::{error::Error, io, path::Path};

use crate::https::{self, ServiceStage};

#[cfg(windows)]
pub(crate) use windows::dispatch;

pub(crate) fn foreground(state: &Path, config: &Path) -> Result<(), Box<dyn Error>> {
    https::serve(state, config, console_stop(), console_status)
}

fn console_status(stage: ServiceStage) -> io::Result<()> {
    if let ServiceStage::Listening(address, backend) = stage {
        crate::control::write_line(
            &mut io::stdout().lock(),
            &serde_json::json!({"status":"ready","address":address.to_string(),"backend":backend}),
        )?;
    }

    #[cfg(target_os = "linux")]
    if std::env::var_os("NOTIFY_SOCKET").is_some() {
        use sd_notify::{NotifyState, notify};
        match stage {
            ServiceStage::Listening(..) => notify(&[NotifyState::Ready])?,
            ServiceStage::Stopping => notify(&[NotifyState::Stopping])?,
            ServiceStage::Recovering => {}
        }
    }
    Ok(())
}

async fn console_stop() -> io::Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut terminate = signal(SignalKind::terminate())?;
        tokio::select! {
            caught = tokio::signal::ctrl_c() => caught,
            _ = terminate.recv() => Ok(()),
        }
    }
    #[cfg(not(unix))]
    {
        tokio::signal::ctrl_c().await
    }
}
