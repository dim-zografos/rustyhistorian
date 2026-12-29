// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{error::Error, ffi::OsString, io, path::Path, time::Duration};

use tokio::sync::oneshot;
use windows_service::{
    define_windows_service,
    service::{
        ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus,
        ServiceType,
    },
    service_control_handler::{self, ServiceControlHandlerResult, ServiceStatusHandle},
    service_dispatcher,
};

use crate::https::{self, ServiceStage};

const SERVICE_NAME: &str = "RustyHistorian";
const START_HINT: Duration = Duration::from_secs(120);
const STOP_HINT: Duration = Duration::from_secs(30);
const SUCCESS: ServiceExitCode = ServiceExitCode::Win32(0);

define_windows_service!(ffi_service_main, service_main);

pub(crate) fn dispatch() -> Result<(), Box<dyn Error>> {
    service_dispatcher::start(SERVICE_NAME, ffi_service_main).map_err(|error| {
        let detail = std::error::Error::source(&error).unwrap_or(&error);
        io::Error::other(format!(
            "could not enter the RustyHistorian service dispatcher: {detail}"
        ))
    })?;
    Ok(())
}

fn service_main(_start_arguments: Vec<OsString>) {
    if let Err(error) = run_service() {
        eprintln!("RustyHistorian service: {error}");
    }
}

fn run_service() -> Result<(), Box<dyn Error>> {
    let (stop, stopped) = oneshot::channel::<()>();
    let mut stop = Some(stop);
    let status = service_control_handler::register(SERVICE_NAME, move |event| match event {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            if let Some(stop) = stop.take() {
                let _ = stop.send(());
            }
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    })?;
    set_status(&status, ServiceState::StartPending, 1, SUCCESS)?;

    let paths = std::env::args_os().skip(2).collect::<Vec<_>>();
    let result = if let [root, config] = paths.as_slice()
        && Path::new(root).is_absolute()
        && Path::new(config).is_absolute()
    {
        https::serve(
            Path::new(root),
            Path::new(config),
            async { stopped.await.map_err(io::Error::other) },
            |stage| {
                let (state, checkpoint) = match stage {
                    ServiceStage::Recovering => (ServiceState::StartPending, 2),
                    ServiceStage::Listening(..) => (ServiceState::Running, 0),
                    ServiceStage::Stopping => (ServiceState::StopPending, 1),
                };
                set_status(&status, state, checkpoint, SUCCESS).map_err(io::Error::other)
            },
        )
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Windows service requires absolute state and configuration paths",
        )
        .into())
    };

    let exit = if result.is_ok() {
        SUCCESS
    } else {
        ServiceExitCode::ServiceSpecific(1)
    };
    let reported = set_status(&status, ServiceState::Stopped, 0, exit);
    result?;
    reported?;
    Ok(())
}

fn set_status(
    handle: &ServiceStatusHandle,
    state: ServiceState,
    checkpoint: u32,
    exit_code: ServiceExitCode,
) -> windows_service::Result<()> {
    handle.set_service_status(service_status(state, checkpoint, exit_code))
}

fn service_status(
    state: ServiceState,
    checkpoint: u32,
    exit_code: ServiceExitCode,
) -> ServiceStatus {
    let wait_hint = match state {
        ServiceState::StartPending => START_HINT,
        ServiceState::StopPending => STOP_HINT,
        _ => Duration::ZERO,
    };
    let controls_accepted = if state == ServiceState::Running {
        ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
    } else {
        ServiceControlAccept::empty()
    };
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted,
        exit_code,
        checkpoint,
        wait_hint,
        process_id: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_states_publish_checkpoints_and_running_accepts_stop_controls() {
        let recovery = service_status(ServiceState::StartPending, 2, SUCCESS);
        assert_eq!(recovery.checkpoint, 2);
        assert_eq!(recovery.wait_hint, START_HINT);
        assert!(recovery.controls_accepted.is_empty());

        let running = service_status(ServiceState::Running, 0, SUCCESS);
        assert_eq!(running.checkpoint, 0);
        assert_eq!(running.wait_hint, Duration::ZERO);
        assert_eq!(
            running.controls_accepted,
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
        );

        let stopping = service_status(ServiceState::StopPending, 1, SUCCESS);
        assert_eq!(stopping.checkpoint, 1);
        assert_eq!(stopping.wait_hint, STOP_HINT);
        assert!(stopping.controls_accepted.is_empty());

        let stopped = service_status(
            ServiceState::Stopped,
            0,
            ServiceExitCode::ServiceSpecific(1),
        );
        assert_eq!(stopped.exit_code, ServiceExitCode::ServiceSpecific(1));
        assert_eq!(stopped.wait_hint, Duration::ZERO);
        assert!(stopped.controls_accepted.is_empty());
    }
}
