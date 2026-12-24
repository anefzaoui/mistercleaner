//! Made-up facts for the page's published screenshots (`MCL_AI_DEMO`, debug and `dev` builds):
//! what the PC a shot is taken on has is nobody else's business.
//!
//! `MCL_AI_DEMO` is `copilot-pc`, or another PC: `win11` (no neural processor), `policy` (an
//! organisation's PC), `win10`, `unread` (nothing could be read), `reading`.

use std::time::Duration;

use mcl_debloat::ai::{Facts, Optional, Policy, Service, Set};

use super::read::Source;
use crate::pages::debloat::demo::var;

/// The made-up source, when one is asked for.
pub fn source() -> Option<Source> {
    Some(match var("MCL_AI_DEMO")?.as_str() {
        "win11" => || Facts {
            npu: Some(false),
            recall: Optional::Missing,
            ..copilot_pc()
        },
        "policy" => || {
            let mut f = copilot_pc();
            for (policy, set) in &mut f.policies {
                *set = Set::To(u32::from(*policy != Policy::AllowRecall));
            }
            f
        },
        "win10" => || Facts {
            build: 19045,
            npu: Some(false),
            recall: Optional::Missing,
            service: Service::None,
            ..copilot_pc()
        },
        "unread" => Facts::default,
        "reading" => || {
            std::thread::sleep(Duration::from_secs(3600));
            Facts::default()
        },
        // Any other word too: a mistyped one never shows this PC's features.
        _ => copilot_pc,
    })
}

pub fn copilot_pc() -> Facts {
    Facts {
        build: 26100,
        packages: Some(vec![
            ("Microsoft.Copilot".into(), [1, 25112, 0, 0]),
            ("Microsoft.Paint".into(), [11, 2510, 0, 0]),
            ("Microsoft.WindowsNotepad".into(), [11, 2510, 0, 0]),
        ]),
        updated_copilot: Some(false),
        recall: Optional::Off,
        policies: Policy::ALL.iter().map(|p| (*p, Set::Not)).collect(),
        npu: Some(true),
        service: Service::Start(3),
    }
}
