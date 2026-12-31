// SPDX-License-Identifier: GPL-3.0-or-later
//! GPU sensors are not read on Linux: a run document has none (`null`).

pub struct Sensors {
    pub limits_w: [Option<f64>; 2],
}

impl Sensors {
    pub fn open(_adapter: &str) -> Option<Self> {
        None
    }

    pub fn values(&self) -> [Option<f64>; 4] {
        [None; 4]
    }
}
