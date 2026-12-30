use anytop::{Dashboard, Update};
use std::{thread, time::Duration};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dashboard = Dashboard::new()
        .title("Import pipeline")
        .theme("dracula")?
        .spawn()?;
    let metrics = dashboard.handle();
    for record in metrics.track("Import records", 0..200) {
        if metrics.is_closed() {
            break;
        }
        thread::sleep(Duration::from_millis(40));
        // Telemetry is best-effort; a user closing the UI must not fail the import.
        let _ = metrics.metric("Queue depth", (200 - record) as f64, "records");
        if record % 20 == 0 {
            let _ = metrics.log("Events", format!("Imported record {record}"));
        }
    }
    if !metrics.is_closed() {
        let _ = metrics.send(Update::Progress {
            id: "Import records".into(),
            current: 200,
            total: 200,
            message: String::new(),
        });
        let _ = metrics.log("Events", "Import complete");
        thread::sleep(Duration::from_secs(2));
    }
    dashboard.finish()?;
    Ok(())
}
