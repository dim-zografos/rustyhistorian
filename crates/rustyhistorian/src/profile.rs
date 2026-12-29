// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

//! Opt-in local timings for synthetic development workloads.

use std::{io::Write, sync::OnceLock, time::Instant};

static ENABLED: OnceLock<bool> = OnceLock::new();

fn enabled() -> bool {
    *ENABLED.get_or_init(|| {
        std::env::var_os("RUSTYHISTORIAN_PROFILE")
            .or_else(|| std::env::var_os("FORGEHISTORIAN_PROFILE"))
            .is_some_and(|v| v == "1")
    })
}

fn emit(category: &str, name: &str, amount: u128) {
    let _ = writeln!(
        std::io::stderr().lock(),
        "rustyhistorian-{category}\t{name}\t{amount}"
    );
}

/// Record one wall-clock interval to standard error when profiling is enabled.
pub struct Span {
    name: &'static str,
    start: Option<Instant>,
}

pub fn span(name: &'static str) -> Span {
    Span {
        name,
        start: enabled().then(Instant::now),
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        if let Some(start) = self.start {
            emit("profile", self.name, start.elapsed().as_nanos());
        }
    }
}

pub(crate) fn size(name: &str, bytes: impl FnOnce() -> usize) {
    if enabled() {
        emit("profile-bytes", name, bytes() as u128);
    }
}

/// Accumulate repeated phases within a batch and emit one sample when it ends.
pub(crate) struct Total {
    name: &'static str,
    elapsed: Option<u128>,
}

impl Total {
    pub(crate) fn new(name: &'static str) -> Self {
        Self {
            name,
            elapsed: enabled().then_some(0),
        }
    }

    pub(crate) fn sample(&mut self) -> Sample<'_> {
        Sample {
            start: self.elapsed.map(|_| Instant::now()),
            elapsed: self.elapsed.as_mut(),
        }
    }
}

impl Drop for Total {
    fn drop(&mut self) {
        if let Some(elapsed) = self.elapsed {
            emit("profile", self.name, elapsed);
        }
    }
}

pub(crate) struct Sample<'a> {
    start: Option<Instant>,
    elapsed: Option<&'a mut u128>,
}

impl Drop for Sample<'_> {
    fn drop(&mut self) {
        if let (Some(start), Some(elapsed)) = (self.start, self.elapsed.as_mut()) {
            **elapsed += start.elapsed().as_nanos();
        }
    }
}
