// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use crate::client::Result;
use serde_json::{Value, json};
use std::{fs::OpenOptions, io::Write, path::Path};

pub const UNITS: [&str; 4] = ["disabled", "months", "years", "seconds"];

pub fn period(unit: &str, input: &str) -> Result<Value> {
    let mut patch =
        json!({"retention_months":null,"retention_years":null,"retention_seconds":null});
    let max = match unit {
        "disabled" => return Ok(patch),
        "seconds" => 9_223_372_036_u64,
        "years" => 300,
        "months" => 3600,
        _ => return Err("Unknown retention unit.".into()),
    };
    let value = input
        .parse::<u64>()
        .ok()
        .filter(|v| (1..=max).contains(v))
        .ok_or_else(|| format!("Enter a whole number between 1 and {max}."))?;
    patch[format!("retention_{unit}")] = json!(value);
    Ok(patch)
}

#[derive(Default)]
pub struct Draft {
    pub unit: usize,
    pub value: String,
}

impl Draft {
    pub fn from_status(config: &Value) -> Result<Self> {
        let mut selected = None;
        for (i, key) in UNITS.iter().enumerate().skip(1) {
            let v = config
                .get(format!("retention_{key}"))
                .ok_or("Server lacks calendar retention support.")?;
            if !v.is_null() {
                if selected.is_some() {
                    return Err("Conflicting periods reported by service.".into());
                }
                let value = v.as_u64().ok_or("Invalid service period.")?.to_string();
                period(key, &value)?;
                selected = Some(Self { unit: i, value });
            }
        }
        Ok(selected.unwrap_or_default())
    }

    pub fn patch(&self) -> Result<String> {
        let next = period(UNITS[self.unit], &self.value)?;
        serde_json::to_string_pretty(&next).map_err(|_| "Cannot format settings.".into())
    }

    // Only the three non-secret retention fields leave the application.
    // Never open the server's private configuration or modify a running service.
    pub fn save(&self, profile: &Path) -> Result<()> {
        let patch = self.patch()?;
        let path = profile.with_file_name("retention.patch.json");
        let mut file=OpenOptions::new().create_new(true).write(true).open(path)
            .map_err(|_|"Cannot create retention.patch.json. Check permissions or move the previous draft.")?;
        file.write_all(patch.as_bytes())
            .and_then(|_| file.sync_all())
            .map_err(|_| "Draft write failed. Discard the incomplete file.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saving_a_draft_never_overwrites_or_reads_the_live_config() {
        let path = std::env::temp_dir().join(format!("retention-draft-{}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        let profile = path.join("admin.json");
        let draft = Draft::from_status(&period("years", "10").unwrap()).unwrap();
        draft.save(&profile).unwrap();
        let next = Draft::from_status(&period("months", "1").unwrap()).unwrap();
        assert!(next.save(&profile).is_err());
        let file = path.join("retention.patch.json");
        let saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(saved, period("years", "10").unwrap());
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(path).unwrap();
    }
    #[test]
    fn old_or_ambiguous_status_cannot_be_used_to_prepare_an_expiry_change() {
        assert!(Draft::from_status(&json!({"retention_seconds":null})).is_err());
        let mut v = period("months", "1").unwrap();
        assert_eq!(Draft::from_status(&v).unwrap().value, "1");
        v["retention_seconds"] = json!(30);
        assert!(Draft::from_status(&v).is_err());
    }
}
