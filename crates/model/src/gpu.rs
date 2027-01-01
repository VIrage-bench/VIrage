// SPDX-License-Identifier: GPL-3.0-or-later
//! Driver sensors are independent of frame timings. Missing readings stay null.
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Nvml,
    AmdAdl,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Readings {
    pub source: Source,
    pub limits_w: [Option<f64>; 2],
    pub samples: Vec<(f64, [Option<f64>; 4])>,
}
const KEYS: [&str; 4] = ["temperature_c", "graphics_mhz", "memory_mhz", "power_w"];
impl Readings {
    pub fn to_json(&self) -> Value {
        if self.samples.is_empty() && self.limits_w == [None, None] {
            return Value::Null;
        }
        let mut summary = json!({});
        for (i, key) in KEYS.iter().enumerate() {
            let mut it = self.samples.iter().filter_map(|(_, row)| row[i]);
            let Some(first) = it.next() else { continue };
            let mut total = first;
            let mut peak = first;
            let mut count = 1;
            for x in it {
                total += x;
                peak = peak.max(x);
                count += 1;
            }
            summary[*key] = json!({"mean":total/f64::from(count),"max":peak,"count":count});
        }
        let [limit, default] = self.limits_w;
        let source = match self.source {
            Source::Nvml => "nvml",
            Source::AmdAdl => "amd_adl",
        };
        json!({"source":source,"power_limit_w":limit,"default_power_limit_w":default,
            "non_default_limit":limit.zip(default).map(|(a,b)|a!=b),
            "columns":["t_s",KEYS[0],KEYS[1],KEYS[2],KEYS[3]],
            "samples":self.samples.iter().map(|(t,x)|json!([t,x[0],x[1],x[2],x[3]])).collect::<Vec<_>>(),
            "summary":summary})
    }
}
pub fn valid(v: &Value) -> bool {
    if v.is_null() {
        return true;
    }
    let read = |val: &Value| {
        if val.is_null() {
            Some(None)
        } else {
            val.as_f64().filter(|n| n.is_finite() && *n >= 0.).map(Some)
        }
    };
    let parse = || {
        let source = match v["source"].as_str()? {
            "nvml" => Source::Nvml,
            "amd_adl" if v["power_limit_w"].is_null() && v["default_power_limit_w"].is_null() => Source::AmdAdl,
            _ => return None,
        };
        let mut data = Readings {
            source,
            limits_w: [
                read(&v["power_limit_w"])?,
                read(&v["default_power_limit_w"])?,
            ],
            ..Default::default()
        };
        let mut prev = -1.;
        for sample in v["samples"].as_array()? {
            let t = sample[0].as_f64()?;
            if t < 0. || t <= prev {
                return None;
            }
            prev = t;
            data.samples.push((
                t,
                [
                    read(&sample[1])?,
                    read(&sample[2])?,
                    read(&sample[3])?,
                    read(&sample[4])?,
                ],
            ));
        }
        Some(data.to_json())
    };
    parse().as_ref() == Some(v)
}
#[test]
fn radeon_preserves_partial_samples_and_does_not_claim_a_power_limit() {
    let d = Readings {
        source: Source::AmdAdl,
        samples: vec![(0., [Some(52.), Some(2100.), None, None])],
        ..Default::default()
    };
    let mut doc = d.to_json();
    assert!(valid(&doc));
    assert_eq!(doc["source"], "amd_adl");
    assert!(doc["non_default_limit"].is_null() && doc["summary"]["power_w"].is_null());
    doc["power_limit_w"] = json!(240.);
    assert!(!valid(&doc));
    doc["source"] = json!("unknown");
    assert!(!valid(&doc));
}

#[test]
fn missing_samples_are_not_zero_and_limit_changes_are_explicit() {
    assert!(Readings::default().to_json().is_null());
    let mut d = Readings {
        source: Source::Nvml,
        limits_w: [Some(300.), Some(320.)],
        samples: vec![],
    };
    d.samples.push((0., [Some(41.), None, None, Some(90.)]));
    d.samples.push((1., [Some(45.), None, None, None]));
    let mut doc = d.to_json();
    assert!(valid(&doc));
    assert_eq!(doc["summary"]["temperature_c"]["mean"], 43.);
    assert_eq!(doc["summary"]["temperature_c"]["max"], 45.);
    assert_eq!(doc["summary"]["power_w"]["mean"], 90.);
    assert!(doc["summary"]["memory_mhz"].is_null());
    assert_eq!(doc["non_default_limit"], true);
    doc["summary"]["temperature_c"]["mean"] = json!(12.);
    assert!(!valid(&doc));
}
