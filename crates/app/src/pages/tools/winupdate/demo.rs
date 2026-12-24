//! Made-up updates for the tests and published pictures (`MCL_UPDATES_DEMO`, debug and `dev`
//! builds): which updates a PC lacks is nobody else's business, and Windows Update is never asked
//! for a picture. A copy that looks at a test profile, or that `MCL_TOOLS_DEMO` asks for made-up
//! entries, shows them too.
//!
//! `MCL_UPDATES_DEMO` is `list`, or a state of the page: `new` (nothing asked yet), `asking`,
//! `none`, `offline`, `off` (the service is disabled), `partly`, `managed`, `win7`, `hidden`,
//! `installed`, `history`, `question`, `terms`, `nopoint`, `results`.

use mcl_winupdate::acts::{Act, Became, Plan, Report};
use mcl_winupdate::history::{Did, Ended, Entry, History};
use mcl_winupdate::standing::Standing;
use mcl_winupdate::update::{
    Answer, Class, Device, Driver, Fail, Id, Restart, Service, Update, What,
};

use super::{Acting, Asked, Source, State, Tab};

/// The made-up state asked for, if any.
pub fn asked_for() -> Option<String> {
    if !cfg!(any(debug_assertions, feature = "dev")) {
        return None;
    }
    let own = std::env::var("MCL_UPDATES_DEMO").ok();
    own.filter(|v| !v.is_empty()).or_else(|| {
        // The app's own tests never ask this PC's Windows Update either.
        crate::tools::demo::asked_for().map(|_| "new".into())
    })
}

/// Made-up answers, and no act: none is done, whatever is asked.
pub const SOURCE: Source = Source {
    standing: || Standing {
        service_off: Some(false),
        windows: (10, 0),
        is_11: true,
        ..Standing::default()
    },
    search: |what, _| {
        Ok(match what {
            What::Offered => offered(),
            What::Installed => installed(),
        })
    },
    history: |_| Ok(history()),
    change: |_, _, _, _| Report::Refused("This copy shows made-up updates. Nothing was changed."),
};

/// Puts the page in the state `which`.
pub fn show(st: &mut State, which: &str) {
    let code = |c: u32| Asked::Failed(Fail::Code(c as i32));
    st.offered = Asked::Have(offered());
    match which {
        "new" => st.offered = Asked::Not,
        "asking" => {
            st.offered = super::Job::start(
                &super::job::THREADS,
                |stop| {
                    while !stop() {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    Err(Fail::Stopped)
                },
                || {},
            )
            .map_or(Asked::Broken, Asked::Going);
        }
        "none" => {
            st.offered = Asked::Have(Answer {
                updates: Vec::new(),
                ..offered()
            });
        }
        "offline" => st.offered = code(0x8024_402C),
        "off" => {
            st.standing.service_off = Some(true);
            st.offered = code(0x8007_0422);
        }
        "partly" => {
            st.offered = Asked::Have(Answer {
                partly: Some(0x8024_4022_u32 as i32),
                unread: 2,
                restart_waits: true,
                ..offered()
            });
        }
        "managed" => {
            st.standing.server = Some("updates.example.com".into());
            st.standing.no_drivers = true;
            let mut answer = offered();
            answer.updates.retain(|u| u.driver.is_none());
            answer.service = Some(Service {
                name: "Windows Server Update Service".into(),
                managed: true,
            });
            st.offered = Asked::Have(answer);
        }
        "win7" => {
            (st.standing.windows, st.standing.is_11) = ((6, 1), false);
            st.offered = code(0x8024_8015);
        }
        "hidden" => st.tab = Tab::Hidden,
        "installed" => {
            st.tab = Tab::Installed;
            st.installed = Asked::Have(installed());
        }
        "history" => {
            st.tab = Tab::History;
            st.history = Asked::Have(history());
        }
        "question" => st.acting = Acting::asking(Plan::new(Act::Install, &offered().updates[..5])),
        "terms" => st.acting = Acting::asking(Plan::new(Act::Install, &offered().updates[3..4])),
        "nopoint" => {
            st.acting = Acting::Asking {
                plan: Plan::new(Act::Install, &offered().updates[..3]),
                no_point: Some("System Restore is turned off for Windows' drive".into()),
                scroll: 0.0,
            };
        }
        "results" => {
            let plan = Plan::new(Act::Install, &offered().updates[..3]);
            let report = Report::Ran(vec![
                Became::Done { restart: true },
                Became::Failed(0x8007_0070_u32 as i32),
                Became::Done { restart: false },
            ]);
            st.ended(&plan, report);
        }
        // `list`, and any other word: a mistyped one never shows this PC's updates.
        _ => {}
    }
}

/// An update's id, made from its number.
fn id(n: u32) -> Id {
    Id {
        guid: format!("00000000-0000-4000-8000-{n:012}"),
        revision: 200,
    }
}

fn update(n: u32, class: Class, title: &str, kb: &str, mb: u64, day: (i64, &str)) -> Update {
    Update {
        id: id(n),
        title: title.into(),
        kbs: (!kb.is_empty())
            .then(|| kb.to_owned())
            .into_iter()
            .collect(),
        class,
        size: Some(mb << 20),
        published: Some((day.0, day.1.into())),
        restart: Restart::May,
        support: (!kb.is_empty()).then(|| format!("https://support.microsoft.com/help/{kb}")),
        ..Update::default()
    }
}

/// Days for the lists: seconds since 1970, and as shown.
const NEW: (i64, &str) = (1_796_688_000, "2026-12-08");
const OLDER: (i64, &str) = (1_794_268_800, "2026-11-10");
const OLD: (i64, &str) = (1_790_553_600, "2026-09-28");

pub fn offered() -> Answer {
    let driver = |n, title: &str, maker: &str, device: &str, has: Option<&str>| Update {
        optional: true,
        kbs: Vec::new(),
        driver: Some(Driver {
            provider: Some(maker.into()),
            model: Some(device.into()),
            date: Some("2026-08-20".into()),
            devices: has
                .map(|v| Device {
                    instance: String::new(),
                    name: device.into(),
                    version: Some(v.into()),
                    ..Device::default()
                })
                .into_iter()
                .collect(),
            ..Driver::default()
        }),
        ..update(n, Class::Driver, title, "", 46, OLD)
    };
    let updates = vec![
        Update {
            restart: Restart::Always,
            severity: Some("Critical".into()),
            ..update(
                1,
                Class::Security,
                "2026-12 Example Cumulative Update for Windows 11 (KB5990001)",
                "5990001",
                812,
                NEW,
            )
        },
        update(
            2,
            Class::Rollup,
            "2026-12 Example Update for .NET (KB5990002)",
            "5990002",
            71,
            NEW,
        ),
        Update {
            restart: Restart::Never,
            ..update(
                3,
                Class::Definitions,
                "Example Definition Update (KB5990003)",
                "5990003",
                4,
                NEW,
            )
        },
        Update {
            optional: true,
            terms: Some(
                "Example licence terms.\n\nThis text stands for the terms an update may come \
                 with. Installing the update accepts them."
                    .into(),
            ),
            ..update(
                4,
                Class::Update,
                "2026-12 Example Preview Update (KB5990004)",
                "5990004",
                640,
                NEW,
            )
        },
        driver(
            5,
            "Example Devices - Net - 12.18.9.23",
            "Example Devices",
            "Example Network Adapter",
            Some("12.17.0.4"),
        ),
        driver(
            6,
            "Sample Audio - Media",
            "Sample Audio GmbH",
            "Sample Sound Card",
            None,
        ),
        Update {
            restart: Restart::Always,
            ..update(
                7,
                Class::Upgrade,
                "Example new version of Windows 11",
                "",
                4300,
                OLDER,
            )
        },
        Update {
            hidden: true,
            optional: true,
            ..update(
                8,
                Class::Update,
                "2026-11 Example Preview Update (KB5980004)",
                "5980004",
                610,
                OLDER,
            )
        },
        Update {
            hidden: true,
            ..driver(
                9,
                "Example Devices - Printer - 4.2.0.1",
                "Example Devices",
                "Example Printer",
                Some("4.1.0.0"),
            )
        },
    ];
    Answer {
        updates,
        service: Some(Service {
            name: "Microsoft Update".into(),
            managed: false,
        }),
        ..Answer::default()
    }
}

pub fn installed() -> Answer {
    let mut answer = offered();
    answer.updates.truncate(5);
    for (i, u) in answer.updates.iter_mut().enumerate() {
        u.id = id(20 + i as u32);
        u.installed = true;
        u.title = u
            .title
            .replace("2026-12", "2026-10")
            .replace("KB599", "KB597");
        for kb in &mut u.kbs {
            *kb = kb.replace("599", "597");
        }
        u.published = Some((OLD.0, OLD.1.into()));
        u.terms = None;
    }
    answer
}

pub fn history() -> History {
    let entry = |title: &str, class, when: (i64, &str), did, ended, code: u32| Entry {
        title: title.into(),
        did,
        ended,
        code: code as i32,
        when: Some((when.0, when.1.into())),
        class,
    };
    History {
        entries: vec![
            entry(
                "Example Definition Update (KB5990003)",
                Class::Definitions,
                (1_796_720_000, "2026-12-08 08:53"),
                Did::Install,
                Ended::Well,
                0,
            ),
            entry(
                "2026-11 Example Cumulative Update for Windows 11 (KB5980001)",
                Class::Security,
                (1_794_300_000, "2026-11-10 08:40"),
                Did::Install,
                Ended::Failed,
                0x8007_0070,
            ),
            entry(
                "Example Devices - Printer - 4.2.0.1",
                Class::Driver,
                (1_794_200_000, "2026-11-09 04:53"),
                Did::Remove,
                Ended::Well,
                0,
            ),
            entry(
                "2026-10 Example Update for .NET (KB5970002)",
                Class::Rollup,
                (1_790_600_000, "2026-09-28 12:53"),
                Did::Install,
                Ended::WithErrors,
                0x8024_0017,
            ),
        ],
        unread: 0,
    }
}
