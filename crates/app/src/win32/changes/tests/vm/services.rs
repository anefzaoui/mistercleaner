//! Services and scheduled tasks for real (#237): a service and tasks of the test's own, and the
//! print spooler for a stop and a start.

use super::*;
use mcl_changes::{Refusal, StartType, Status, TaskCopy};

const PRINTING: &str = "Spooler";

/// A command of Windows' own, with no window; whether it did it.
fn command(program: &str, args: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    std::process::Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .is_ok_and(|out| out.status.success())
}

/// A service of this run that nothing starts, deleted when the test ends.
struct OwnService(String);

impl OwnService {
    fn new() -> OwnService {
        let name = format!("MisterCleanerTest-{}", unique());
        let program = r"C:\Windows\System32\svchost.exe -k mcltest";
        let args = ["create", &name, "binPath=", program, "start=", "demand"];
        assert!(command("sc.exe", &args), "no test service");
        OwnService(name)
    }
}

impl Drop for OwnService {
    fn drop(&mut self) {
        command("sc.exe", &["delete", &self.0]);
    }
}

/// A folder of this run in the scheduler, with one task that nothing starts; both go in the end.
struct OwnTask(String);

impl OwnTask {
    fn new(runs_as: &str) -> OwnTask {
        let task = OwnTask(format!(r"\MisterCleanerTest-{}\Paper Boat", unique()));
        let saved = TaskCopy {
            xml: format!(
                "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\
                 <Task version=\"1.2\" \
                 xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\
                 <RegistrationInfo><Description>Bär &amp; Boot</Description></RegistrationInfo>\
                 <Triggers/><Principals><Principal id=\"Author\">{runs_as}</Principal></Principals>\
                 <Settings><Enabled>true</Enabled></Settings><Actions Context=\"Author\"><Exec>\
                 <Command>cmd.exe</Command><Arguments>/c exit</Arguments></Exec></Actions></Task>"
            ),
            security: "D:(A;;FA;;;BA)(A;;FA;;;SY)(A;;FR;;;BU)".to_owned(),
        };
        Win32System::new()
            .put_task_back(&task.0, &saved, true)
            .expect("a test task");
        task
    }
}

impl Drop for OwnTask {
    fn drop(&mut self) {
        command("schtasks.exe", &["/delete", "/f", "/tn", &self.0]);
    }
}

fn engine() -> Engine<Probe> {
    let top = super::super::super::program_data().unwrap();
    let config = Config {
        side: Side::Windows,
        dir: top.join("Mister Cleaner").join("changes"),
        protected_paths: vec![top.join("Mister Cleaner")],
        protected_keys: Vec::new(),
    };
    let (engine, _) = Engine::open(Probe::new(Win32System::new()), config).expect("engine opens");
    engine
}

/// Makes `changes`, looks, undoes them.
fn round(changes: Vec<Change>, made: impl FnOnce(&Win32System)) {
    let mut engine = engine();
    let preview = engine.preview("Test", changes);
    for item in preview.items() {
        assert_eq!(item.action, Action::Apply, "{}", item.text());
    }
    let report = engine
        .run(&preview, &mut |_: &mcl_changes::SysError| true)
        .expect("batch runs");
    assert_eq!(report.outcome, Outcome::Complete, "{report:?}");
    made(&Win32System::new());
    let batch = report.batch.unwrap();
    let undo = engine.undo_batch(batch, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    let steps = &engine.batch(batch).unwrap().steps;
    assert!(steps.values().all(|s| s.status == Status::Undone));
}

#[test]
#[ignore = "test machines only: makes a service"]
fn vm_a_services_start_type_goes_and_comes_back() {
    elevated();
    let own = OwnService::new();
    let start = |start| Change::ServiceStart {
        service: own.0.clone(),
        start,
    };
    let now = |sys: &Win32System| sys.service(&own.0).unwrap().unwrap();
    let mut sys = Win32System::new();
    use StartType::{Automatic, AutomaticDelayed, Disabled, Manual};
    for before in [Manual, Automatic, AutomaticDelayed, Disabled] {
        for after in [Manual, Automatic, AutomaticDelayed, Disabled] {
            if before == after {
                continue;
            }
            sys.set_service_start(&own.0, before).unwrap();
            assert_eq!(now(&sys).stays, None);
            round(vec![start(after)], |sys| assert_eq!(now(sys).start, after));
            assert_eq!(now(&sys).start, before, "{before:?} to {after:?}");
            // What the disk has is looked at, not only flushed.
            sys.service_on_disk(&own.0, before).unwrap();
            assert!(sys.service_on_disk(&own.0, after).is_err());
        }
    }
}

#[test]
#[ignore = "test machines only: stops the print spooler"]
fn vm_a_service_is_stopped_disabled_and_brought_back() {
    elevated();
    let mut sys = Win32System::new();
    sys.set_service_running(PRINTING, true).unwrap();
    let before = sys.service(PRINTING).unwrap().unwrap();
    assert!(before.running && before.stoppable && !before.between);
    let service = PRINTING.to_owned();
    let changes = vec![
        Change::ServiceRun {
            service: service.clone(),
            run: false,
        },
        Change::ServiceStart {
            service,
            start: StartType::Disabled,
        },
    ];
    round(changes, |sys| {
        let now = sys.service(PRINTING).unwrap().unwrap();
        assert_eq!((now.running, now.start), (false, StartType::Disabled));
    });
    assert_eq!(sys.service(PRINTING).unwrap().unwrap(), before);
}

#[test]
#[ignore = "test machines only: asks to change Windows' own services"]
fn vm_what_windows_keeps_is_refused_in_the_preview() {
    elevated();
    let engine = engine();
    let refused = |service: &str| {
        let change = Change::ServiceStart {
            service: service.to_owned(),
            start: StartType::Disabled,
        };
        engine.preview("Test", vec![change]).items()[0]
            .action
            .clone()
    };
    assert_eq!(refused("RpcSs"), Action::Refused(Refusal::Protected));
    assert_eq!(refused("Tcpip"), Action::Refused(Refusal::Driver));
    // Deleted while something has it open: it goes later, and nothing is changed until then.
    let own = OwnService::new();
    let _open = super::super::super::services::hold(&own.0);
    assert!(command("sc.exe", &["delete", &own.0]));
    assert_eq!(refused(&own.0), Action::Refused(Refusal::BeingDeleted));
}

#[test]
#[ignore = "test machines only: makes scheduled tasks"]
fn vm_a_task_is_switched_deleted_and_put_back_as_it_was() {
    elevated();
    for runs_as in [
        "<UserId>S-1-5-18</UserId><RunLevel>HighestAvailable</RunLevel>",
        "<GroupId>S-1-5-32-545</GroupId>",
    ] {
        let own = OwnTask::new(runs_as);
        let task = own.0.clone();
        let mut sys = Win32System::new();
        let before = sys.task(&task).unwrap().unwrap();
        assert!(before.enabled && before.writable && before.comes_back);
        let off = Change::Task {
            task: task.clone(),
            enabled: false,
        };
        round(vec![off], |sys| {
            assert!(!sys.task(&task).unwrap().unwrap().enabled);
        });
        sys.task_on_disk(&task, Some(true)).unwrap();
        assert!(sys.task_on_disk(&task, Some(false)).is_err());
        assert!(sys.task_on_disk(&task, None).is_err());
        let delete = Change::DeleteTask { task: task.clone() };
        round(vec![delete], |sys| {
            assert_eq!(sys.task(&task).unwrap(), None);
        });
        let after = sys.task(&task).unwrap().unwrap();
        assert_eq!(after.copy.security, before.copy.security);
        assert_eq!(after.copy.xml, before.copy.xml);
    }
}
