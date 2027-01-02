// SPDX-License-Identifier: GPL-3.0-or-later
//! Read-only smoke test for the sensor interface without launching a port.
fn main() {
    let name = std::env::args().nth(1).expect("exact DXGI adapter name");
    let Some(device) = virage_sys::gpu::Sensors::open(&name) else {
        println!("Not available");
        return;
    };
    let mut readings = virage_model::gpu::Readings {
        source: device.source(),
        limits_w: device.limits_w,
        ..Default::default()
    };
    let start = std::time::Instant::now();
    for i in 0..5 {
        if i > 0 {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        readings
            .samples
            .push((start.elapsed().as_secs_f64(), device.values()));
    }
    let doc = readings.to_json();
    assert!(virage_model::gpu::valid(&doc));
    println!("{doc}");
}
