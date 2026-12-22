//! What the log says about a settings file that can't be used: the key, never a value (a person's
//! folders and names may be in one).
//!
//! A program of its own, with this one test and a log for the whole process: tracing remembers for
//! every thread whether somebody listens to a line, as the first thread to reach it found. Beside
//! other tests, one without a log could reach a line first, and this one then saw nothing.

use std::io;
use std::sync::{Arc, Mutex};

use mcl_settings::{Document, Settings, Store};
use serde_json::json;

#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<u8>>>);

impl io::Write for Lines {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Lines {
    /// What was logged since the last call.
    fn take(&self) -> String {
        String::from_utf8(std::mem::take(&mut *self.0.lock().unwrap())).unwrap()
    }
}

#[test]
fn the_log_names_a_key_that_can_not_be_read_but_never_a_value() {
    let lines = Lines::default();
    let to = lines.clone();
    tracing_subscriber::fmt()
        .with_max_level(tracing_subscriber::filter::LevelFilter::TRACE)
        .with_writer(move || to.clone())
        .init();
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    let open = || drop(Store::<Settings>::open(dir.path()));

    let newer = json!({
        "version": Settings::VERSION + 1,
        "language": ["secret-one"],
        "check_updates_at_start": "secret-two",
        "last_section": "secret-three",
        "theme": { "secret-four": 5 },
        "new": "secret-five"
    });
    std::fs::write(&p, newer.to_string()).unwrap();
    open();
    let log = lines.take();
    for key in ["language", "check_updates_at_start", "theme"] {
        assert!(log.contains(&format!("\"{key}\" can't be read")), "{log}");
    }
    assert!(!log.contains("secret"), "{log}");

    // Damaged, and a backup in this version's own format with a wrong value: the same.
    std::fs::write(&p, "{ \"language\": \"secret-six").unwrap();
    let backup = json!({ "version": 1, "theme": ["secret-seven"] });
    std::fs::write(dir.path().join("settings.json.bak"), backup.to_string()).unwrap();
    open();
    let log = lines.take();
    assert!(log.contains("damaged"), "{log}");
    assert!(!log.contains("secret"), "{log}");
}
