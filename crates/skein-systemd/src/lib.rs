// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! systemd over D-Bus (ADR-097, ADR-186): a proxy of the parts of `org.freedesktop.systemd1` the
//! client uses, and jobs waited for as `systemctl` waits for them. [`Systemd`] listens for the
//! manager's `JobRemoved` signals before it asks for the job, then waits for the signal of its job,
//! whose result is `done` only if the unit got where it was sent (for a start, past
//! `ExecStartPost` and, for `Type=notify`, its readiness). Resetting a unit's failed state
//! (`ResetFailedUnit`, ADR-108) is no job. Units are named by a [`UnitName`], checked where it is
//! made. Ports stay with the consumers (ADR-175), which implement their own over [`Systemd`].
//!
//! Every command waits for systemd as long as the connection's [`Bound`] allows (ADR-192, ADR-199):
//! at most a given time, radiod's commands, or as `systemctl` waits, skein-sim's alone. A command
//! that runs out of time fails with [`SystemdError::Timeout`] and leaves its job to systemd: the
//! client cancels nothing, and the unit's own timeouts end what it stopped waiting for.

use std::fmt;
use std::future::Future;
use std::io;
use std::pin::{Pin, pin};
use std::str::FromStr;
use std::time::Duration;

use futures::future::{Either, select};
use futures::stream::FusedStream;
use futures::{Stream, StreamExt as _};
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use tokio::time::{Instant, timeout_at};
use zbus::proxy::CacheProperties;
use zbus::{Connection, OwnedObjectPath};

/// The job mode of every job the client asks for: `systemctl`'s default.
const JOB_MODE: &str = "replace";
/// How long each of `systemctl`'s D-Bus calls waits for its reply, the bound of
/// [`Bound::AsSystemctl`]'s calls (ADR-199 item 2): `sd_bus_set_method_call_timeout(3)`, "a
/// predefined method call timeout of 25 seconds" unless `$SYSTEMD_BUS_TIMEOUT` sets another
/// (systemd 262.2's `BUS_DEFAULT_TIMEOUT`, `src/libsystemd/sd-bus/bus-internal.h`).
pub const BUS_DEFAULT_TIMEOUT: Duration = Duration::from_secs(25);
/// The longest unit name, its type's suffix included (systemd.unit(5), *Description*).
const UNIT_NAME_MAX_LEN: usize = 255;

#[zbus::proxy(
    interface = "org.freedesktop.systemd1.Manager",
    default_service = "org.freedesktop.systemd1",
    default_path = "/org/freedesktop/systemd1"
)]
trait Manager {
    /// Asks for the manager's signals, `JobRemoved` among them.
    fn subscribe(&self) -> zbus::Result<()>;

    /// The unit's object, loaded if it is not.
    fn load_unit(&self, name: &str) -> zbus::Result<OwnedObjectPath>;

    fn start_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;

    fn stop_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;

    /// Resets the unit's failed state, and with it its start rate limit.
    fn reset_failed_unit(&self, name: &str) -> zbus::Result<()>;

    /// A job ended, with `result`.
    #[zbus(signal)]
    fn job_removed(
        &self,
        id: u32,
        job: OwnedObjectPath,
        unit: String,
        result: String,
    ) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.systemd1.Unit",
    default_service = "org.freedesktop.systemd1",
    assume_defaults = false
)]
trait Unit {
    #[zbus(property)]
    fn active_state(&self) -> zbus::Result<String>;
}

#[zbus::proxy(
    interface = "org.freedesktop.systemd1.Service",
    default_service = "org.freedesktop.systemd1",
    assume_defaults = false
)]
trait Service {
    /// Why the service last stopped: `success`, `exit-code`, `signal`, `timeout`, ….
    #[zbus(property)]
    fn result(&self) -> zbus::Result<String>;
}

/// How long the client waits for systemd (ADR-192 item 2, ADR-199): for each command, its job and
/// its D-Bus calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bound {
    /// At most this long for each command, its job and its calls together; each D-Bus call of the
    /// connection, a consumer's own included, at most this long too (zbus's method timeout).
    /// radiod's commands, below its watchdog's ping interval (ADR-192).
    Within(Limit),
    /// As `systemctl` waits: each D-Bus call at most [`BUS_DEFAULT_TIMEOUT`], and a job until it
    /// ends, which the unit's own timeouts bound (`systemctl` waits for its jobs with no bound of
    /// its own, systemd 262.2 `src/shared/bus-wait-for-jobs.c`). skein-sim's alone: a daemon
    /// passes [`Within`](Self::Within), so no command outlasts its watchdog (ADR-199).
    AsSystemctl,
}

impl Bound {
    /// How long each D-Bus call of the connection waits for its reply.
    #[must_use]
    pub const fn method_timeout(self) -> Duration {
        match self {
            Self::Within(limit) => limit.get(),
            Self::AsSystemctl => BUS_DEFAULT_TIMEOUT,
        }
    }

    /// When a command that starts now must have its answer: none under
    /// [`AsSystemctl`](Self::AsSystemctl), whose jobs the units' timeouts bound, nor for a limit
    /// beyond tokio's clock, which no job outlasts.
    fn deadline(self) -> Option<Instant> {
        match self {
            Self::Within(limit) => Instant::now().checked_add(limit.get()),
            Self::AsSystemctl => None,
        }
    }
}

/// The time [`Bound::Within`] gives each command: longer than zero, as a bound of zero would fail
/// every command before systemd could answer. Only [`Limit::new`] makes one:
///
/// ```compile_fail,E0423
/// use skein_systemd::Limit;
///
/// let zero = Limit(std::time::Duration::ZERO);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit(Duration);

impl Limit {
    /// `limit`, if it is longer than zero.
    #[must_use]
    pub const fn new(limit: Duration) -> Option<Self> {
        if limit.is_zero() {
            None
        } else {
            Some(Self(limit))
        }
    }

    /// The time.
    #[must_use]
    pub const fn get(self) -> Duration {
        self.0
    }
}

/// A connection to systemd on the system bus, which starts, stops and looks at units, each command
/// within the connection's [`Bound`].
#[derive(Debug, Clone)]
pub struct Systemd {
    connection: Connection,
    manager: ManagerProxy<'static>,
    bound: Bound,
}

impl Systemd {
    /// Connects to systemd and subscribes to its signals; each D-Bus call of the connection then
    /// waits at most `bound`'s [method timeout](Bound::method_timeout). Connecting is bounded call
    /// by call, not as a whole, so a daemon connects before it reports ready, outside the loop
    /// that pings its watchdog.
    ///
    /// # Errors
    /// [`SystemdError::Bus`] if the bus cannot be reached or does not answer in time.
    pub async fn connect(bound: Bound) -> Result<Self, SystemdError> {
        let connection = zbus::connection::Builder::system()
            .method_timeout(bound.method_timeout())
            .build()
            .await?;
        let manager = ManagerProxy::new(&connection).await?;
        manager.subscribe().await?;
        Ok(Self {
            connection,
            manager,
            bound,
        })
    }

    /// The connection to the system bus, which a consumer's own proxies of other services on it
    /// share (skein-sim's machined), with its method timeout: a call of theirs that runs out of
    /// time fails with zbus's `InputOutput` error of kind `TimedOut`.
    ///
    /// Every reply on it waits while a stream of signals on it is full (zbus's queue of 64 per
    /// match rule), so a consumer keeps reading a stream it opens here, or drops it, and polls each
    /// command's future to its end or drops it: one held unpolled, as a `select!` arm not taken,
    /// leaves its job's signals unread and holds back the other calls' replies (#767).
    #[must_use]
    pub const fn connection(&self) -> &Connection {
        &self.connection
    }

    /// Starts `unit` and waits until it has started.
    ///
    /// # Errors
    /// [`SystemdError::Job`] or [`SystemdError::UnknownJobResult`] if the start did not succeed,
    /// [`SystemdError::NoJobResult`] if the signals ended first, [`SystemdError::Timeout`] if it
    /// outlasted the bound, or a bus error.
    pub async fn start(&self, unit: &UnitName) -> Result<(), SystemdError> {
        bounded(self.bound, Command::Start, unit, |deadline| {
            self.job(unit, Job::Start, deadline)
        })
        .await
    }

    /// Stops `unit` and waits until it has stopped.
    ///
    /// # Errors
    /// [`SystemdError::Job`] or [`SystemdError::UnknownJobResult`] if the stop did not succeed,
    /// [`SystemdError::NoJobResult`] if the signals ended first, [`SystemdError::Timeout`] if it
    /// outlasted the bound, or a bus error.
    pub async fn stop(&self, unit: &UnitName) -> Result<(), SystemdError> {
        bounded(self.bound, Command::Stop, unit, |deadline| {
            self.job(unit, Job::Stop, deadline)
        })
        .await
    }

    /// The state `unit` is in.
    ///
    /// # Errors
    /// [`SystemdError::UnknownState`] for a state this systemd added, [`SystemdError::Timeout`] if
    /// systemd did not answer within the bound, or a bus error.
    pub async fn state(&self, unit: &UnitName) -> Result<ActiveState, SystemdError> {
        bounded(self.bound, Command::State, unit, |_| async {
            let path = self.manager.load_unit(unit.as_str()).await?;
            let state = UnitProxy::builder(&self.connection)
                .path(path)
                .cache_properties(CacheProperties::No)
                .build()
                .await?
                .active_state()
                .await?;
            state.parse().map_err(|source| SystemdError::UnknownState {
                unit: unit.clone(),
                source,
            })
        })
        .await
    }

    /// Resets `unit`'s failed state and its start rate limit, as `systemctl reset-failed`.
    ///
    /// # Errors
    /// [`SystemdError::Timeout`] if systemd did not answer within the bound, or a bus error.
    pub async fn reset_failed(&self, unit: &UnitName) -> Result<(), SystemdError> {
        bounded(self.bound, Command::ResetFailed, unit, |_| async {
            Ok(self.manager.reset_failed_unit(unit.as_str()).await?)
        })
        .await
    }

    /// `job` of `unit`, explained by `deadline`, the command's, if it fails.
    async fn job(
        &self,
        unit: &UnitName,
        job: Job,
        deadline: Option<Instant>,
    ) -> Result<(), SystemdError> {
        // Listening first, so the signal of a job that ends at once is not missed.
        let removed = self.manager.receive_job_removed().await?;
        let call = async {
            Ok(match job {
                Job::Start => self.manager.start_unit(unit.as_str(), JOB_MODE).await?,
                Job::Stop => self.manager.stop_unit(unit.as_str(), JOB_MODE).await?,
            })
        };
        let signals = removed.map(|signal| {
            let args = signal.args()?;
            Ok((args.job().clone(), args.result().clone()))
        });
        job_ended(job, unit, call, signals, async || {
            explanation_by(deadline, self.service_result(unit)).await
        })
        .await
    }

    /// Why a service last stopped, to explain a job that failed.
    async fn service_result(&self, unit: &UnitName) -> Result<String, SystemdError> {
        let path = self.manager.load_unit(unit.as_str()).await?;
        Ok(ServiceProxy::builder(&self.connection)
            .path(path)
            .cache_properties(CacheProperties::No)
            .build()
            .await?
            .result()
            .await?)
    }
}

/// The outcome of `command` on `unit`, `request` given the command's deadline, within `bound`
/// (ADR-192 item 2). Under [`Bound::Within`] a request still pending at its deadline is dropped,
/// and with it its `JobRemoved` signals, so a late signal of its job reaches no later command, each
/// of which waits for its own job's ([`job_ended`]); the job goes on, and the unit's own timeouts
/// end it. A D-Bus call that ran out of the connection's method timeout fails the command as a
/// timeout too.
async fn bounded<T, F>(
    bound: Bound,
    command: Command,
    unit: &UnitName,
    request: impl FnOnce(Option<Instant>) -> F,
) -> Result<T, SystemdError>
where
    F: Future<Output = Result<T, SystemdError>>,
{
    let timeout = |bound| SystemdError::Timeout {
        command,
        unit: unit.clone(),
        bound,
    };
    let deadline = bound.deadline();
    let outcome = match deadline {
        Some(at) => match timeout_at(at, request(deadline)).await {
            Ok(outcome) => outcome,
            Err(_elapsed) => return Err(timeout(bound.method_timeout())),
        },
        None => request(None).await,
    };
    // zbus's error says no more than that the call timed out, which the timeout says with its bound.
    outcome.map_err(|error| {
        if is_call_timeout(&error) {
            timeout(bound.method_timeout())
        } else {
            error
        }
    })
}

/// Why a service stopped, if systemd says so by `deadline`, its command's: a job systemd reported
/// failed stays a failure (`job-failed`) when its explanation does not come in time. At the
/// deadline itself this timer and the command's end together, and tokio's `Timeout` polls the
/// future it wraps before its own timer (tokio 1.55, `time/timeout.rs`), so this one ends first.
async fn explanation_by(
    deadline: Option<Instant>,
    explanation: impl Future<Output = Result<String, SystemdError>>,
) -> Option<String> {
    match deadline {
        Some(deadline) => timeout_at(deadline, explanation).await.ok()?.ok(),
        None => explanation.await.ok(),
    }
}

/// Whether `error` is a D-Bus call that ran out of the connection's method timeout: zbus's
/// `InputOutput` error of kind `TimedOut` (zbus 6.11, `connection::Builder::method_timeout`).
fn is_call_timeout(error: &SystemdError) -> bool {
    matches!(
        error,
        SystemdError::Bus(zbus::Error::InputOutput(e)) if e.kind() == io::ErrorKind::TimedOut
    )
}

/// How `job` of `unit` ended, from the manager's `JobRemoved` signals (`(job, result)`) on a
/// subscription made before `call` asked for the job, whose reply is the job's object.
///
/// The signals are read from the subscription on, while `call` is pending too: every stream of
/// one match rule shares one zbus channel of 64 messages, and zbus's reader waits for room in it
/// before it reads on (zbus 6.11.1, `Connection`; `DEFAULT_MAX_QUEUED`), so signals left unread
/// would hold back `call`'s reply, and with it every reply on the connection (#767). Those that
/// come before the reply are kept, as one of them may be the job's own. A job that did not end
/// `done` is explained by `explain`, awaited only once the signals are dropped, for the same
/// reason.
async fn job_ended(
    job: Job,
    unit: &UnitName,
    call: impl Future<Output = Result<OwnedObjectPath, SystemdError>>,
    signals: impl Stream<Item = zbus::Result<(OwnedObjectPath, String)>>,
    explain: impl AsyncFnOnce() -> Option<String>,
) -> Result<(), SystemdError> {
    let result = {
        let mut signals = pin!(signals.fuse());
        let (path, early) = asked(call, signals.as_mut()).await?;
        match early.into_iter().find(|(ended, _)| *ended == path) {
            Some((_, result)) => result,
            None => loop {
                let Some(signal) = signals.next().await else {
                    return Err(SystemdError::NoJobResult {
                        job,
                        unit: unit.clone(),
                    });
                };
                let (ended, result) = signal?;
                if ended == path {
                    break result;
                }
            },
        }
    };
    match result.parse() {
        Ok(JobResult::Done) => Ok(()),
        Ok(
            result @ (JobResult::Canceled
            | JobResult::Timeout
            | JobResult::Failed
            | JobResult::Dependency
            | JobResult::Skipped
            | JobResult::Invalid
            | JobResult::Assert
            | JobResult::Unsupported
            | JobResult::Collected
            | JobResult::Once
            | JobResult::Frozen
            | JobResult::Concurrency),
        ) => Err(SystemdError::Job {
            job,
            unit: unit.clone(),
            result,
            unit_result: explain().await,
        }),
        // Not `done` either: a failure, which says what systemd said.
        Err(source) => Err(SystemdError::UnknownJobResult {
            job,
            unit: unit.clone(),
            source,
            unit_result: explain().await,
        }),
    }
}

/// The job's object from `call`, and the `JobRemoved` signals read while it was pending, in their
/// order: [`job_ended`] reads them so that zbus's queue never fills while the reply is on its way.
/// They are kept as the job's path and result alone, at most the method timeout's worth of
/// signals, each concurrent command its own. They are not filtered by unit: a signal names the
/// unit's own name, which differs from the one asked for when that is an alias, and [`UnitName`]
/// does not tell an alias from a unit's name. A stream that ends leaves the call to finish alone.
async fn asked<S>(
    call: impl Future<Output = Result<OwnedObjectPath, SystemdError>>,
    mut signals: Pin<&mut S>,
) -> Result<(OwnedObjectPath, Vec<(OwnedObjectPath, String)>), SystemdError>
where
    S: FusedStream<Item = zbus::Result<(OwnedObjectPath, String)>>,
{
    let mut call = pin!(call);
    let mut early = Vec::new();
    loop {
        if signals.is_terminated() {
            return Ok((call.await?, early));
        }
        match select(call.as_mut(), signals.next()).await {
            Either::Left((path, _)) => return Ok((path?, early)),
            Either::Right((Some(signal), _)) => early.push(signal?),
            Either::Right((None, _)) => {}
        }
    }
}

/// The name of a unit systemd loads: a plain unit's (`wmediumd.service`) or a template's
/// instance's (`container@skein-7.service`). systemd.unit(5), *Description*: a prefix of ASCII
/// letters, digits, `:`, `-`, `_`, `.` and `\`, then a dot and the unit's type, 255 characters at
/// most; an instance's prefix is its template's name, a single `@` and the instance. A template's
/// own name (`container@.service`) is none: systemd loads, starts and stops only its instances.
/// It is checked once, where it is made ([`FromStr`], [`TryFrom<String>`]).
///
/// The field is private, so code outside this module cannot build one unchecked:
///
/// ```compile_fail,E0423
/// use skein_systemd::UnitName;
///
/// let template = UnitName("container@.service".to_owned());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UnitName(String);

impl UnitName {
    /// The name.
    #[must_use]
    pub const fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl FromStr for UnitName {
    type Err = UnitNameError;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::try_from(name.to_owned())
    }
}

impl TryFrom<String> for UnitName {
    type Error = UnitNameError;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        match check_unit_name(&name) {
            Ok(()) => Ok(Self(name)),
            Err(problem) => Err(UnitNameError { name, problem }),
        }
    }
}

impl fmt::Display for UnitName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why `name` is no [`UnitName`], if it is not one.
fn check_unit_name(name: &str) -> Result<(), UnitNameProblem> {
    let (prefix, suffix) = name.rsplit_once('.').ok_or(UnitNameProblem::NoType)?;
    suffix
        .parse::<UnitType>()
        .map_err(UnitNameProblem::UnknownType)?;
    match prefix.split_once('@') {
        None => check_name_part(prefix)?,
        Some((_, "")) => return Err(UnitNameProblem::Template),
        Some((template, instance)) => {
            check_name_part(template)?;
            check_name_part(instance)?;
        }
    }
    // Every character is ASCII by now, so its bytes count its characters.
    if name.len() > UNIT_NAME_MAX_LEN {
        return Err(UnitNameProblem::TooLong(name.len()));
    }
    Ok(())
}

/// Why `part` of a unit name's prefix (a plain unit's whole prefix, a template's name or an
/// instance) is not one or more of the characters systemd.unit(5) allows, if it is not: a second
/// `@` is none of them.
fn check_name_part(part: &str) -> Result<(), UnitNameProblem> {
    if part.is_empty() {
        return Err(UnitNameProblem::Empty);
    }
    match part.chars().find(|&c| !is_unit_name_char(c)) {
        Some(c) => Err(UnitNameProblem::Character(c)),
        None => Ok(()),
    }
}

/// Whether a unit name's prefix may hold `c` (systemd.unit(5), *Description*).
const fn is_unit_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | '_' | '.' | '\\')
}

/// A unit's type, the suffix of its name (systemd.unit(5), *Description*); its text form is
/// systemd's (ADR-094).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
enum UnitType {
    /// A service.
    #[strum(to_string = "service")]
    Service,
    /// A socket.
    #[strum(to_string = "socket")]
    Socket,
    /// A device.
    #[strum(to_string = "device")]
    Device,
    /// A mount point.
    #[strum(to_string = "mount")]
    Mount,
    /// An automount point.
    #[strum(to_string = "automount")]
    Automount,
    /// A swap file or partition.
    #[strum(to_string = "swap")]
    Swap,
    /// A start-up target.
    #[strum(to_string = "target")]
    Target,
    /// A watched path.
    #[strum(to_string = "path")]
    Path,
    /// A timer.
    #[strum(to_string = "timer")]
    Timer,
    /// A resource management slice.
    #[strum(to_string = "slice")]
    Slice,
    /// A group of processes created elsewhere.
    #[strum(to_string = "scope")]
    Scope,
}

impl TextForm for UnitType {
    const WHAT: &'static str = "unit type";
}

/// Text that is no [`UnitName`]; its source says what is wrong with it.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{name:?} is not a unit name")]
pub struct UnitNameError {
    name: String,
    #[source]
    problem: UnitNameProblem,
}

/// What makes text no [`UnitName`] (systemd.unit(5), *Description*).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
enum UnitNameProblem {
    /// No dot, so no type.
    #[error("no type suffix")]
    NoType,
    /// A suffix that is no unit type.
    #[error("the type suffix")]
    UnknownType(#[source] UnknownName),
    /// A template's own name: only its instances are units.
    #[error("a template's name, whose instances are units")]
    Template,
    /// Nothing before the type, or before the `@`.
    #[error("an empty name before its type or its `@`")]
    Empty,
    /// A character unit names do not have, or a second `@`.
    #[error("the character {0:?}")]
    Character(char),
    /// More than 255 characters, as many as it has.
    #[error("{0} characters, more than {UNIT_NAME_MAX_LEN}")]
    TooLong(usize),
}

/// How a job ended, as its `JobRemoved` signal says: systemd's `job_result_table` (`src/core/job.c`,
/// v262), of which `org.freedesktop.systemd1(5)` lists the first six. Its text form is systemd's
/// (ADR-094).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub enum JobResult {
    /// It did what it was asked.
    #[strum(to_string = "done")]
    Done,
    /// Cancelled before it finished.
    #[strum(to_string = "canceled")]
    Canceled,
    /// Its timeout elapsed.
    #[strum(to_string = "timeout")]
    Timeout,
    /// It failed.
    #[strum(to_string = "failed")]
    Failed,
    /// A job it depended on failed.
    #[strum(to_string = "dependency")]
    Dependency,
    /// It did not apply to the unit's state.
    #[strum(to_string = "skipped")]
    Skipped,
    /// A reload of a unit that does not run.
    #[strum(to_string = "invalid")]
    Invalid,
    /// An assertion of the unit did not hold.
    #[strum(to_string = "assert")]
    Assert,
    /// The unit's type is not supported here.
    #[strum(to_string = "unsupported")]
    Unsupported,
    /// Collected: nothing needed it any more.
    #[strum(to_string = "collected")]
    Collected,
    /// The unit was started before and starts only once.
    #[strum(to_string = "once")]
    Once,
    /// The unit is frozen.
    #[strum(to_string = "frozen")]
    Frozen,
    /// The unit's slice reached its concurrency limit.
    #[strum(to_string = "concurrency")]
    Concurrency,
}

impl TextForm for JobResult {
    const WHAT: &'static str = "job result";
}

/// A job the client asks systemd for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(VariantArray))]
pub enum Job {
    /// Starting a unit.
    Start,
    /// Stopping a unit.
    Stop,
}

impl fmt::Display for Job {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Start => "starting",
            Self::Stop => "stopping",
        })
    }
}

/// A command of the client's, which its [`Bound`] bounds: a job, or a request that is none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(VariantArray))]
pub enum Command {
    /// Starting a unit, a job.
    Start,
    /// Stopping a unit, a job.
    Stop,
    /// Reading a unit's state.
    State,
    /// Resetting a unit's failed state.
    ResetFailed,
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Start => "starting",
            Self::Stop => "stopping",
            Self::State => "reading the state of",
            Self::ResetFailed => "resetting the failed state of",
        })
    }
}

/// A unit's `ActiveState` (`org.freedesktop.systemd1(5)`); its text form is systemd's (ADR-094).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub enum ActiveState {
    /// Started.
    #[strum(to_string = "active")]
    Active,
    /// Reloading its configuration.
    #[strum(to_string = "reloading")]
    Reloading,
    /// Not started, or stopped.
    #[strum(to_string = "inactive")]
    Inactive,
    /// Stopped by a failure.
    #[strum(to_string = "failed")]
    Failed,
    /// Starting.
    #[strum(to_string = "activating")]
    Activating,
    /// Stopping.
    #[strum(to_string = "deactivating")]
    Deactivating,
    /// Being maintained (a clean or freeze operation).
    #[strum(to_string = "maintenance")]
    Maintenance,
    /// Refreshing its mounts or images.
    #[strum(to_string = "refreshing")]
    Refreshing,
}

impl TextForm for ActiveState {
    const WHAT: &'static str = "active state";
}

impl ActiveState {
    /// Whether the unit's processes may be running: any state but stopped.
    #[must_use]
    pub const fn is_running(self) -> bool {
        match self {
            Self::Inactive | Self::Failed => false,
            Self::Active
            | Self::Reloading
            | Self::Activating
            | Self::Deactivating
            | Self::Maintenance
            | Self::Refreshing => true,
        }
    }
}

/// systemd did not do what it was asked.
#[derive(Debug, Error)]
pub enum SystemdError {
    /// The bus, or a reply that is not what the interface says.
    #[error("D-Bus")]
    Bus(#[from] zbus::Error),
    /// A job ended without doing what it was asked.
    #[error("{job} {unit}: job {result}{}", explained(.unit_result.as_deref()))]
    Job {
        /// The job.
        job: Job,
        /// The unit.
        unit: UnitName,
        /// How it ended: anything but [`JobResult::Done`].
        result: JobResult,
        /// Why the service stopped, as systemd says, when it is a service.
        unit_result: Option<String>,
    },
    /// A job ended with a result this systemd has and skein-systemd does not know, which is not
    /// `done`.
    #[error("{job} {unit}: a job result skein-systemd does not know{}", explained(.unit_result.as_deref()))]
    UnknownJobResult {
        /// The job.
        job: Job,
        /// The unit.
        unit: UnitName,
        /// The result's name.
        #[source]
        source: UnknownName,
        /// Why the service stopped, as systemd says, when it is a service.
        unit_result: Option<String>,
    },
    /// The signals ended before the job's.
    #[error("{job} {unit}: no result from systemd")]
    NoJobResult {
        /// The job.
        job: Job,
        /// The unit.
        unit: UnitName,
    },
    /// A state this systemd has and skein-systemd does not know.
    #[error("{unit} is in a state skein-systemd does not know")]
    UnknownState {
        /// The unit.
        unit: UnitName,
        /// The state's name.
        #[source]
        source: UnknownName,
    },
    /// A command outlasted the connection's [`Bound`] (ADR-192 item 2): its job had not ended, or
    /// a D-Bus call had no reply. A job goes on; the unit's own timeouts end it.
    #[error("{command} {unit}: no answer from systemd within {} ms", .bound.as_millis())]
    Timeout {
        /// The command.
        command: Command,
        /// The unit.
        unit: UnitName,
        /// How long the client waited: the bound, or a D-Bus call's method timeout.
        bound: Duration,
    },
}

impl SystemdError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Bus(_) => "dbus",
            Self::Job { .. } => "job-failed",
            Self::UnknownJobResult { .. } => "unknown-job-result",
            Self::NoJobResult { .. } => "no-job-result",
            Self::UnknownState { .. } => "unknown-unit-state",
            Self::Timeout { .. } => "command-timeout",
        }
    }
}

/// What a failed job's message adds: why the service stopped, if systemd said.
fn explained(unit_result: Option<&str>) -> String {
    unit_result.map_or_default(|r| format!(" (the service's result: {r})"))
}

#[cfg(any(test, feature = "test-util"))]
pub mod testing;
#[cfg(test)]
mod tests;
