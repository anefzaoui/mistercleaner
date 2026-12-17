//! Custom Clean's state across frames: both lists with their ticks, the applications being found,
//! and Analyze. The page draws it and passes its clicks on; the work runs in the background
//! ([`super::task`]).

use std::sync::Arc;

use mcl_cleaners::Item;

use super::account::Account;
use super::catalog::{self, Row};
use super::task::{Analyzing, Detecting, Report, Selected};

/// What a tab is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Windows,
    Applications,
}

/// Where Analyze is.
pub enum Run {
    Idle,
    /// Asked for before the installed applications were found: it starts once they are.
    Finding,
    Running(Analyzing),
    Done(Report),
}

/// Calls for the window to be drawn again (a thread's work is ready).
pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Custom {
    windows: Vec<Row>,
    windows_on: Vec<bool>,
    /// The Applications tab's rows, once the installed applications are found.
    apps: Option<Vec<Row>>,
    apps_on: Vec<bool>,
    detecting: Option<Detecting>,
    pub run: Run,
    defs: fn() -> &'static [Item],
    account: Option<Arc<Account>>,
}

impl Default for Custom {
    fn default() -> Custom {
        Custom::new(|| &mcl_cleaners::definitions().items[..], None)
    }
}

impl Custom {
    /// With the definitions `defs` gives, for `account` (`None`: the account this copy cleans,
    /// worked out when first needed).
    pub fn new(defs: fn() -> &'static [Item], account: Option<Arc<Account>>) -> Custom {
        let windows = catalog::windows_rows();
        Custom {
            windows_on: catalog::defaults(&windows),
            windows,
            apps: None,
            apps_on: Vec::new(),
            detecting: None,
            run: Run::Idle,
            defs,
            account,
        }
    }

    fn account(&mut self) -> Arc<Account> {
        self.account
            .get_or_insert_with(|| Arc::new(Account::current()))
            .clone()
    }

    /// A tab's rows and their ticks; the Applications tab has none until its applications are
    /// found ([`Custom::find_apps`]).
    pub fn rows(&self, tab: Tab) -> (&[Row], &[bool]) {
        match tab {
            Tab::Windows => (&self.windows, &self.windows_on),
            Tab::Applications => (self.apps.as_deref().unwrap_or(&[]), &self.apps_on),
        }
    }

    /// Ticks or unticks row `i` of `tab` (a group row has no tick).
    pub fn toggle(&mut self, tab: Tab, i: usize) {
        let (rows, on) = match tab {
            Tab::Windows => (&self.windows[..], &mut self.windows_on),
            Tab::Applications => (self.apps.as_deref().unwrap_or(&[]), &mut self.apps_on),
        };
        if let (Some(Row::Item { .. }), Some(t)) = (rows.get(i), on.get_mut(i)) {
            *t = !*t;
        }
    }

    /// Whether the installed applications are being looked for.
    pub fn finding_apps(&self) -> bool {
        self.detecting.is_some()
    }

    /// Starts looking for the installed applications, once.
    pub fn find_apps(&mut self, wake: &Wake) {
        if self.apps.is_some() || self.detecting.is_some() {
            return;
        }
        let account = self.account();
        let wake = wake.clone();
        let defs = self.defs;
        self.detecting = Some(Detecting::start(Box::new(defs), account, move || wake()));
    }

    /// The Analyze button: starts Analyze of what is ticked on both tabs (once the applications
    /// are found), or cancels the one running.
    pub fn analyze(&mut self, wake: &Wake) {
        match &self.run {
            Run::Running(a) => a.cancel(),
            Run::Finding => self.run = Run::Idle,
            Run::Idle | Run::Done(_) => {
                if self.apps.is_some() {
                    self.start(wake);
                } else {
                    self.find_apps(wake);
                    self.run = Run::Finding;
                }
            }
        }
    }

    fn start(&mut self, wake: &Wake) {
        let account = self.account();
        let wake = wake.clone();
        let defs = self.defs;
        self.run = Run::Running(Analyzing::start(
            self.selected(),
            Box::new(defs),
            account,
            move || wake(),
        ));
    }

    /// The ticked rows of both tabs, Windows first.
    pub fn selected(&self) -> Vec<Selected> {
        let tabs = [
            (&self.windows[..], &self.windows_on),
            (self.apps.as_deref().unwrap_or(&[]), &self.apps_on),
        ];
        tabs.into_iter()
            .flat_map(|(rows, on)| rows.iter().zip(on.iter()))
            .filter_map(|(row, on)| match row {
                Row::Item {
                    group, label, defs, ..
                } if *on => Some(Selected {
                    label: format!("{group} - {label}"),
                    defs: defs.clone(),
                }),
                _ => None,
            })
            .collect()
    }

    /// Takes what the background work has finished. Returns whether some is still running (the
    /// window then draws again soon, for the progress).
    pub fn tick(&mut self, wake: &Wake) -> bool {
        if let Some(rows) = self.detecting.as_ref().and_then(Detecting::poll) {
            self.apps_on = catalog::defaults(&rows);
            self.apps = Some(rows);
            self.detecting = None;
            if matches!(self.run, Run::Finding) {
                self.start(wake);
            }
        }
        if let Run::Running(a) = &self.run
            && let Some(report) = a.poll()
        {
            self.run = Run::Done(report);
        }
        self.detecting.is_some() || matches!(self.run, Run::Running(_) | Run::Finding)
    }
}
