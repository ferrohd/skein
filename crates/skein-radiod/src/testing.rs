// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fakes and constructors for radiod's tests: a units' port that answers each unit's reads as
//! scripted, on tokio's clock, and records them; the reference node's configurations, loaded from
//! files as radiod loads them; the unit's watchdog; a runtime on paused time; and a log capture.

use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use proptest::prelude::*;
use strum::VariantArray;

use skein_api::radiod::{Action, Actions, BandSteps};
use skein_api::testing::PASSPHRASE;
use skein_common::name::UnknownName;
use skein_common::radio::Band;
use skein_config::fixtures::{DEFAULTS_TOML, PROFILES_JSON};
use skein_config::{Loaded, Paths};
use skein_radio_core::testing::GROUND;
use skein_runtime::WatchdogTimeout;
use skein_systemd::{ActiveState, COMMAND_BOUND, Command, SystemdError, UnitName};
use tokio::time::Instant;
use tracing::Level;
use tracing::subscriber::DefaultGuard;

use crate::units::{Supplicants, UnitStates};

/// More reads than any test makes: a loop that spins reaches it at once on paused time, and fails
/// there instead of hanging until nextest's timeout (#840's review).
const READ_LIMIT: usize = 100;

/// The unit's `WatchdogSec=` (07 §8.1).
const WATCHDOG_SEC: Duration = Duration::from_secs(10);

/// How the fake answers a read.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Answer {
    /// The unit is in this state.
    State(ActiveState),
    /// systemd did not answer within the connection's bound.
    Timeout,
    /// The unit is in a state skein-systemd does not know.
    UnknownState,
}

impl Answer {
    /// The read's result for `unit`.
    fn result(self, unit: UnitName) -> Result<ActiveState, SystemdError> {
        match self {
            Self::State(state) => Ok(state),
            Self::Timeout => Err(SystemdError::Timeout {
                command: Command::State,
                unit,
                bound: COMMAND_BOUND.get(),
            }),
            Self::UnknownState => Err(SystemdError::UnknownState {
                unit,
                source: UnknownName::of::<ActiveState>("hibernating"),
            }),
        }
    }
}

/// One read as a script has it: its answer, given after its delay on tokio's clock.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Scripted {
    pub(crate) answer: Answer,
    pub(crate) delay: Duration,
}

/// The units' port, faked: each unit's reads as its script has them, the script repeated once
/// done; each read recorded with its unit and its instant, and a panic past [`READ_LIMIT`]. Its
/// clones share the record.
#[derive(Debug, Clone)]
pub(crate) struct FakeUnits {
    scripts: Arc<HashMap<UnitName, Vec<Scripted>>>,
    reads: Arc<Mutex<Vec<(Instant, UnitName)>>>,
}

impl FakeUnits {
    /// `mesh24`'s unit reads as `mesh24` has it, `mesh5`'s as `mesh5`.
    ///
    /// # Panics
    /// If a script is empty.
    #[track_caller]
    pub(crate) fn scripted(mesh24: Vec<Scripted>, mesh5: Vec<Scripted>) -> Self {
        assert!(
            !mesh24.is_empty() && !mesh5.is_empty(),
            "a script reads once"
        );
        let units = Supplicants::new();
        Self {
            scripts: Arc::new(HashMap::from([
                (units.unit(Band::Mesh24).clone(), mesh24),
                (units.unit(Band::Mesh5).clone(), mesh5),
            ])),
            reads: Arc::default(),
        }
    }

    /// Every read of `mesh24`'s unit answers `mesh24`, of `mesh5`'s `mesh5`, each after `delay`.
    pub(crate) fn answering(mesh24: Answer, mesh5: Answer, delay: Duration) -> Self {
        Self::scripted(
            vec![Scripted {
                answer: mesh24,
                delay,
            }],
            vec![Scripted {
                answer: mesh5,
                delay,
            }],
        )
    }

    /// Both units inactive, as on a node radiod has started nothing on, answered at once.
    pub(crate) fn inactive() -> Self {
        let inactive = Answer::State(ActiveState::Inactive);
        Self::answering(inactive, inactive, Duration::ZERO)
    }

    /// Both units active, as on a node whose bands run, answered at once.
    pub(crate) fn active() -> Self {
        let active = Answer::State(ActiveState::Active);
        Self::answering(active, active, Duration::ZERO)
    }

    /// The reads so far, each with its instant, in their order.
    #[track_caller]
    pub(crate) fn reads(&self) -> Vec<(Instant, UnitName)> {
        self.reads.lock().expect("not poisoned").clone()
    }
}

impl UnitStates for FakeUnits {
    fn state(
        &self,
        unit: &UnitName,
    ) -> impl Future<Output = Result<ActiveState, SystemdError>> + Send {
        let unit = unit.clone();
        let scripts = Arc::clone(&self.scripts);
        let reads = Arc::clone(&self.reads);
        async move {
            let (all, earlier) = {
                let mut reads = reads.lock().expect("not poisoned");
                let earlier = reads.iter().filter(|(_, read)| *read == unit).count();
                reads.push((Instant::now(), unit.clone()));
                (reads.len(), earlier)
            };
            assert!(all <= READ_LIMIT, "{all} unit reads: the loop spins");
            let Scripted { answer, delay } = scripts
                .get(&unit)
                .and_then(|script| script.iter().cycle().nth(earlier))
                .copied()
                .unwrap_or_else(|| panic!("{unit} is no band's unit"));
            tokio::time::sleep(delay).await;
            answer.result(unit)
        }
    }
}

/// What `skein_config::load` gives for the reference node's defaults and profiles, with the
/// `node.toml` and the passphrase file of these contents where there are, as radiod loads them.
#[track_caller]
pub(crate) fn loaded(node_toml: Option<&[u8]>, passphrase: Option<&[u8]>) -> Loaded {
    let dir = tempfile::tempdir().expect("a directory");
    let paths = Paths {
        defaults: dir.path().join("defaults.toml"),
        node: dir.path().join("node.toml"),
        passphrase: dir.path().join("mesh-passphrase"),
        profiles: dir.path().join("profiles.json"),
    };
    fs::write(&paths.defaults, DEFAULTS_TOML).expect("defaults.toml written");
    fs::write(&paths.profiles, PROFILES_JSON).expect("profiles.json written");
    if let Some(bytes) = node_toml {
        fs::write(&paths.node, bytes).expect("node.toml written");
    }
    if let Some(bytes) = passphrase {
        fs::write(&paths.passphrase, bytes).expect("the passphrase written");
    }
    skein_config::load(&paths)
}

/// A fresh node: no `node.toml` and no passphrase (ADR-079), both bands down.
#[track_caller]
pub(crate) fn fresh_node() -> Loaded {
    loaded(None, None)
}

/// skein-radio-core's `GROUND` node, provisioned: both bands run.
#[track_caller]
pub(crate) fn ground() -> Loaded {
    ground_with(PASSPHRASE)
}

/// skein-radio-core's `GROUND` node with the passphrase file's content `passphrase`.
#[track_caller]
pub(crate) fn ground_with(passphrase: &[u8]) -> Loaded {
    loaded(Some(GROUND.as_bytes()), Some(passphrase))
}

/// The unit's watchdog, `WatchdogSec=10s` (07 §8.1): a ping every 5 s.
pub(crate) fn watchdog() -> WatchdogTimeout {
    WatchdogTimeout::from(Some(WATCHDOG_SEC))
}

/// A band's steps with `actions`, as `/state` carries them.
#[track_caller]
pub(crate) fn acting(actions: &[Action]) -> BandSteps {
    BandSteps::Act(Actions::try_from(actions.to_vec()).expect("a band's actions"))
}

/// `future`'s output on a runtime of its own whose clock is paused, as `#[tokio::test(start_paused
/// = true)]` has it: for property tests, whose cases each need one.
#[track_caller]
pub(crate) fn on_paused_time<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .expect("a runtime")
        .block_on(future)
}

/// A writer of the log lines a test captures.
#[derive(Debug, Clone, Default)]
pub(crate) struct Captured(Arc<Mutex<Vec<u8>>>);

impl Captured {
    /// The lines so far.
    #[track_caller]
    pub(crate) fn text(&self) -> String {
        String::from_utf8(self.0.lock().expect("not poisoned").clone()).expect("UTF-8")
    }
}

impl io::Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .expect("not poisoned")
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The log of this thread's events up to `level`, without times, until the guard's drop.
pub(crate) fn logging(level: Level) -> (Captured, DefaultGuard) {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_max_level(level)
        .with_ansi(false)
        .without_time()
        .finish();
    (captured, tracing::subscriber::set_default(subscriber))
}

/// How a unit answers a read, as any script may have it.
pub(crate) fn answer() -> impl Strategy<Value = Answer> {
    prop_oneof![
        proptest::sample::select(ActiveState::VARIANTS.to_vec()).prop_map(Answer::State),
        Just(Answer::Timeout),
        Just(Answer::UnknownState),
    ]
}

/// One read of a script: any answer, after any delay within radiod's bound (ADR-208).
pub(crate) fn scripted() -> impl Strategy<Value = Scripted> {
    let bound = u64::try_from(COMMAND_BOUND.get().as_millis()).expect("a bound of milliseconds");
    (answer(), 0..=bound).prop_map(|(answer, ms)| Scripted {
        answer,
        delay: Duration::from_millis(ms),
    })
}

/// A node a property test runs radiod on.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Node {
    Fresh,
    Ground,
}

impl Node {
    /// Its configuration.
    pub(crate) fn loaded(self) -> Loaded {
        match self {
            Self::Fresh => fresh_node(),
            Self::Ground => ground(),
        }
    }
}
