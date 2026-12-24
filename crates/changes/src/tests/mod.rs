//! The engine against [`FakeSystem`]: nothing here touches the real registry, files, services,
//! tasks, apps or restore points. Only the journal and the key exports are real files, in a
//! temporary folder.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use crate::fake::FakeSystem;
use crate::{
    BatchReport, Change, Config, Engine, Preview, Recovery, RegKey, RegRoot, Side, SysError, System,
};

mod again;
mod apps;
mod batch;
mod counted;
mod crash;
mod cuts;
mod damage;
mod folder_again;
mod freed;
mod full;
mod guard;
mod holding;
mod keys;
mod kinds;
mod leftovers;
mod outcomes;
mod power;
mod progress;
mod registry;
mod room;
mod set_start;
mod side;
mod take;

/// A test's world: a fake system, and a real temporary folder for the engine's own files.
struct Env {
    tmp: TempDir,
    fake: FakeSystem,
}

impl Env {
    fn new() -> Env {
        let env = Env {
            tmp: tempfile::tempdir().expect("temporary folder"),
            fake: FakeSystem::new(),
        };
        // The data folder is on the fake's disk too, so its identity can be checked, and on the
        // volume of the tests' `D:` paths: the holding area takes only what is on its volume.
        env.fake.put_dir(env.tmp.path());
        // (The folder above it too, where a neighbour of the data folder is made.)
        let temp = env.tmp.path().parent().unwrap_or(env.tmp.path());
        env.fake.set_volume(temp, FakeSystem::drive('D'));
        env
    }

    /// The engine's folder, inside the "data folder" (the temporary folder).
    fn dir(&self) -> PathBuf {
        self.tmp.path().join("changes")
    }

    fn config(&self) -> Config {
        Config {
            side: Side::Windows,
            dir: self.dir(),
            protected_paths: vec![
                self.tmp.path().to_owned(),
                PathBuf::from(r"C:\Program Files\Mister Cleaner"),
            ],
            protected_keys: vec![RegKey::new(
                RegRoot::LocalMachine,
                r"SOFTWARE\Mister Cleaner",
            )],
        }
    }

    /// Opens an engine that finds nothing to recover.
    fn open(&self) -> Engine<FakeSystem> {
        let (engine, recovery) = self.reopen();
        assert!(recovery.found.is_empty(), "{recovery:?}");
        assert!(recovery.interrupted.is_empty(), "{recovery:?}");
        engine
    }

    fn reopen(&self) -> (Engine<FakeSystem>, Recovery) {
        Engine::open(self.fake.clone(), self.config()).expect("engine opens")
    }

    fn journal(&self) -> Vec<crate::journal::Record> {
        crate::journal::read(&self.dir().join(crate::journal::FILE)).expect("journal reads")
    }
}

fn yes(_: &SysError) -> bool {
    true
}

/// Previews and runs, going on without a restore point if need be.
fn run(engine: &mut Engine<FakeSystem>, changes: Vec<Change>) -> BatchReport {
    let preview = engine.preview("Test", changes);
    engine.run(&preview, &mut yes).expect("batch runs")
}

/// Runs a preview while the fake system "crashes" (panics); the engine is dropped, as a dead
/// process's would be.
fn run_crashing(engine: Engine<FakeSystem>, preview: &Preview) {
    let mut engine = engine;
    let result = catch_unwind(AssertUnwindSafe(|| engine.run(preview, &mut yes)));
    assert!(result.is_err(), "the fake system was to crash");
    drop(engine);
}

fn hklm(path: &str) -> RegKey {
    RegKey::new(RegRoot::LocalMachine, path)
}

fn hkcu(path: &str) -> RegKey {
    RegKey::new(RegRoot::CurrentUser, path)
}

fn p(s: &str) -> PathBuf {
    PathBuf::from(s)
}

/// Whether the fake has something at this path.
fn exists(env: &Env, path: &Path) -> bool {
    env.fake.path_info(path).expect("path reads").is_some()
}

/// A small deterministic random source (xorshift64), for property-style cases that repeat
/// exactly.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.max(1))
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn coin(&mut self) -> bool {
        self.below(2) == 0
    }

    fn bytes(&mut self, max: u64) -> Vec<u8> {
        (0..self.below(max + 1))
            .map(|_| self.next() as u8)
            .collect()
    }
}
