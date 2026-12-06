//! The job queue: inputs in, effects out. It owns every job and never blocks, sleeps or touches
//! the world, which keeps its tests free of threads.

use std::path::PathBuf;

use pastegrab_domain::job::{
    FailureKind, JobEvent, JobId, JobState, Permits, Step, Waiting, schedule,
};
use pastegrab_domain::link::{Intent, Link, analyze};
use pastegrab_domain::network::{
    BridgeMode, BrowserChoice, DownloadRoute, NetworkConfig, ProxyMode,
};
use pastegrab_domain::plan::{FetchPlan, Machine, Section, Trim, plan_fetch};
use pastegrab_domain::profile::{HeightCap, ProfileKind};

use crate::failure::Failure;
use crate::ports::{Choices, Resolved, Source, ViewUpdate};

/// How often a retryable failure sends a job back to the probe.
const MAX_RETRIES: u8 = 2;

/// How pastegrab checks for and announces newer versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdatePrefs {
    /// Run the daily background check for newer releases.
    pub auto_check: bool,
    /// Announce available updates with sound, Windows notification and banner.
    pub notify: bool,
}

impl Default for UpdatePrefs {
    fn default() -> Self {
        Self {
            auto_check: true,
            notify: true,
        }
    }
}

/// User-editable preferences from the Settings dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preferences {
    /// Whether focusing the window picks up a link from the clipboard.
    pub clipboard: bool,
    /// Whether closing the window hides it in the system tray instead of exiting.
    pub close_to_tray: bool,
    /// Height cap override for the default «Видео» profile.
    pub height_cap: HeightCap,
    /// Maximum parallel downloads (`1..=4`).
    pub downloads: u8,
    /// Proxy routing mode.
    pub proxy: ProxyMode,
    /// Browser cookie source for yt-dlp.
    pub browser: BrowserChoice,
    /// When downloads go through a browser's extension.
    pub bridge: BridgeMode,
    /// Automatic update checks and update notifications.
    pub updates: UpdatePrefs,
    /// Send a one-time anonymized hardware snapshot (OS, CPU, GPU) per version.
    pub telemetry: bool,
}

/// The person's choices and the machine's limits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The profile for video links.
    pub profile: ProfileKind,
    /// The screen the height cap fits.
    pub machine: Machine,
    /// Where finished files go.
    pub dest: PathBuf,
    /// pastegrab's own folder: probe output, caches, logs.
    pub data: PathBuf,
    /// Steps at once.
    pub permits: Permits,
    /// The highest tutorial version already seen.
    pub tutorial: u32,
    /// Whether focusing the window picks up a link from the clipboard.
    pub clipboard: bool,
    /// Whether closing the window hides it in the system tray instead of exiting.
    pub close_to_tray: bool,
    /// Override for the screen-based video height cap.
    pub height_cap: HeightCap,
    /// Saved override for parallel downloads (`None` follows `deploy.json`).
    pub downloads_override: Option<u8>,
    /// Proxy routing mode.
    pub proxy: ProxyMode,
    /// Browser cookie source for yt-dlp.
    pub browser: BrowserChoice,
    /// When downloads go through a browser's extension.
    pub bridge: BridgeMode,
    /// Automatic update checks and update notifications.
    pub updates: UpdatePrefs,
    /// Send a one-time anonymized hardware snapshot (OS, CPU, GPU) per version.
    pub telemetry: bool,
    /// Last seen app version, saved so the "updated" banner shows once per release.
    pub last_version: Option<String>,
}

/// A paste and the choices made with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paste {
    /// The pasted text.
    pub text: String,
    /// A profile for every link in it; music links otherwise default to sound only.
    pub profile: Option<ProfileKind>,
    /// Only this part of each video.
    pub section: Option<Section>,
    /// Each job waits after its probe until `Input::Start`.
    pub hold: bool,
    /// A browser route from that browser's toolbar button; otherwise direct.
    pub route: DownloadRoute,
}

/// Everything that reaches the core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// Text from the clipboard, a drop or the command line.
    Paste(Paste),
    /// Stop a job for good.
    Cancel(JobId),
    /// Hold a job.
    Pause(JobId),
    /// Continue a held job.
    Resume(JobId),
    /// Start a stopped job over.
    Retry(JobId),
    /// Start a stopped job over through a connected browser.
    RetryViaBrowser(JobId),
    /// Drop ended (done, failed or cancelled) jobs from the queue.
    ClearEnded,
    /// Let a held job download.
    Start(JobId),
    /// Another profile; a probed job gets a new plan from the same probe.
    Profile(JobId, ProfileKind),
    /// Another fragment range; a probed job gets a new plan from the same probe.
    Section(JobId, Option<Section>),
    /// Another destination folder for jobs that haven't started their download.
    Dest(PathBuf),
    /// The profile later video links start with.
    DefaultProfile(ProfileKind),
    /// The person finished or skipped this tutorial version.
    TutorialSeen(u32),
    /// The person has seen the release version banner for this version.
    VersionSeen(String),
    /// Preferences saved from the Settings dialog.
    Preferences(Preferences),
    /// Whether any browser's extension is connected to the bridge.
    BridgeStatus(bool),
    /// A worker finished a step.
    Done(JobId, Outcome),
    /// The program is closing; cancel active jobs and clean working folders.
    Shutdown,
}

/// What a worker reports for its step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The probe's answer.
    Probed(Result<Resolved, Failure>),
    /// The downloaded file.
    Fetched(Result<PathBuf, Failure>),
    /// The file in its final place and its byte size when known.
    Converted(Result<(PathBuf, Option<u64>), Failure>),
}

impl Outcome {
    /// The failure outcome for `step`, for a worker that panicked or couldn't start.
    #[must_use]
    pub fn failed(step: Step, failure: Failure) -> Self {
        match step {
            Step::Probe => Self::Probed(Err(failure)),
            Step::Fetch => Self::Fetched(Err(failure)),
            Step::Convert => Self::Converted(Err(failure)),
        }
    }

    const fn step(&self) -> Step {
        match self {
            Self::Probed(_) => Step::Probe,
            Self::Fetched(_) => Step::Fetch,
            Self::Converted(_) => Step::Convert,
        }
    }
}

/// What the runtime does for the core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Run a step on a worker.
    Start(JobId, Task),
    /// Cancel the job's running step.
    Stop(JobId),
    /// Remove working folders for a cancelled job once its worker has exited.
    Clean(JobId, Vec<PathBuf>),
    /// Tell the view.
    Show(ViewUpdate),
    /// Keep the person's choices for the next start.
    Save(Choices),
    /// Update live network preferences for subsequent steps.
    Network(NetworkConfig),
}

/// A step with everything its worker needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Task {
    /// Ask the site.
    Probe(ProbeTask),
    /// Download.
    Fetch(FetchTask),
    /// Inspect, convert if needed, and move into place.
    Convert(ConvertTask),
}

impl Task {
    /// The step this task carries out.
    #[must_use]
    pub const fn step(&self) -> Step {
        match self {
            Self::Probe(_) => Step::Probe,
            Self::Fetch(_) => Step::Fetch,
            Self::Convert(_) => Step::Convert,
        }
    }
}

/// What a probe needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeTask {
    /// The link.
    pub link: Link,
    /// The job's own folder for the engine's output.
    pub work_dir: PathBuf,
    /// Impersonate a browser, after a bot filter refused the plain client.
    pub impersonate: bool,
    /// Directly, or through a browser's extension.
    pub route: DownloadRoute,
}

/// What a fetch needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchTask {
    /// The formats.
    pub plan: FetchPlan,
    /// Where they come from.
    pub source: Source,
    /// A folder on the destination's volume.
    pub work_dir: PathBuf,
    /// Directly, or through a browser's extension.
    pub route: DownloadRoute,
}

/// What the convert step needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConvertTask {
    /// The downloaded file.
    pub file: PathBuf,
    /// The profile it has to match.
    pub profile: ProfileKind,
    /// The title the file is named after.
    pub title: String,
    /// The name when the title has nothing usable.
    pub fallback: String,
    /// Seconds, for progress.
    pub duration: Option<u32>,
    /// The destination folder.
    pub dest: PathBuf,
    /// Exact cut made locally when section fetch fell back to the whole stream.
    pub trim: Option<Trim>,
    /// Working folders to remove once the file is in place.
    pub cleanup: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SectionMode {
    /// Ask yt-dlp/ffmpeg to fetch only the requested time range.
    Remote,
    /// Download the whole stream and trim locally in ffmpeg.
    LocalTrim,
}

#[derive(Debug)]
struct Job {
    id: JobId,
    link: Link,
    profile: ProfileKind,
    section: Option<Section>,
    section_mode: SectionMode,
    state: JobState,
    resolved: Option<Resolved>,
    plan: Option<FetchPlan>,
    fetch_dir: Option<PathBuf>,
    fetched: Option<PathBuf>,
    cleaned: bool,
    retries: u8,
    impersonate: bool,
    held: bool,
    /// The route the job runs on now; a fallback can move it to a browser.
    route: DownloadRoute,
    /// The route the paste asked for, which a plain retry goes back to.
    pasted_route: DownloadRoute,
}

/// Every job and the rules that move them.
#[derive(Debug)]
pub struct Queue {
    settings: Settings,
    jobs: Vec<Job>,
    next_id: u64,
    bridge_connected: bool,
}

impl Job {
    /// Probed and waiting for the person, or for a profile it can meet.
    fn waits_for_start(&self) -> bool {
        self.state == JobState::Ready && (self.held || self.plan.is_none())
    }
}

impl Queue {
    /// An empty queue.
    #[must_use]
    pub const fn new(settings: Settings) -> Self {
        Self {
            settings,
            jobs: Vec::new(),
            next_id: 1,
            bridge_connected: false,
        }
    }

    /// Applies `input` and returns what the runtime has to do, steps to start included.
    pub fn handle(&mut self, input: Input) -> Vec<Effect> {
        let mut fx = Vec::new();
        match input {
            Input::Paste(paste) => self.paste(&paste, &mut fx),
            Input::Cancel(id) => self.interrupt(id, JobEvent::Cancel, &mut fx),
            Input::Pause(id) => self.interrupt(id, JobEvent::Pause, &mut fx),
            Input::Resume(id) => {
                self.apply(id, JobEvent::Resume, &mut fx);
            }
            Input::Retry(id) => self.retry_job(id, None, &mut fx),
            Input::RetryViaBrowser(id) => {
                self.retry_job(id, Some(DownloadRoute::Browser(None)), &mut fx);
            }
            Input::ClearEnded => {
                self.jobs.retain(|j| !j.state.is_over());
                return fx;
            }
            Input::BridgeStatus(connected) => {
                self.bridge_changed(connected, &mut fx);
                if connected {
                    return fx;
                }
            }
            Input::Start(id) => {
                if let Some(job) = self.job(id) {
                    job.held = false;
                }
            }
            Input::Profile(id, profile) => self.reprofile(id, profile, &mut fx),
            Input::Section(id, section) => self.resection(id, section, &mut fx),
            Input::Dest(dest) => {
                if dest != self.settings.dest {
                    self.settings.dest = dest;
                    fx.push(self.choices());
                }
                return fx;
            }
            Input::DefaultProfile(profile) => {
                if profile != self.settings.profile {
                    self.settings.profile = profile;
                    fx.push(self.choices());
                }
                return fx;
            }
            Input::TutorialSeen(version) => {
                if version > self.settings.tutorial {
                    self.settings.tutorial = version;
                    fx.push(self.choices());
                }
                return fx;
            }
            Input::VersionSeen(version) => {
                if self.settings.last_version.as_deref() != Some(version.as_str()) {
                    self.settings.last_version = Some(version);
                    fx.push(self.choices());
                }
                return fx;
            }
            Input::Preferences(prefs) => self.set_preferences(prefs, &mut fx),
            Input::Done(id, outcome) => self.done(id, outcome, &mut fx),
            Input::Shutdown => {
                self.shutdown(&mut fx);
                return fx;
            }
        }
        self.start_steps(&mut fx);
        fx
    }

    /// Nothing runs or waits; only paused, held or finished jobs remain.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.jobs.iter().all(|j| {
            j.state.is_over() || matches!(j.state, JobState::Paused(_)) || j.waits_for_start()
        })
    }

    /// Every job's state, in queue order.
    #[must_use]
    pub fn states(&self) -> Vec<(JobId, JobState)> {
        self.jobs.iter().map(|j| (j.id, j.state)).collect()
    }

    fn job(&mut self, id: JobId) -> Option<&mut Job> {
        let idx = self.jobs.binary_search_by_key(&id, |j| j.id).ok()?;
        self.jobs.get_mut(idx)
    }

    fn paste(&mut self, paste: &Paste, fx: &mut Vec<Effect>) {
        let links = analyze(&paste.text);
        if links.is_empty() {
            fx.push(Effect::Show(ViewUpdate::NoLinks));
        }
        for link in links {
            let key = link.dedup_key_ref();
            let mut active = false;
            let mut retryable = None;
            for job in self.jobs.iter().rev() {
                if job.link.dedup_key_ref() != key {
                    continue;
                }
                if !job.state.is_over() {
                    active = true;
                    break;
                }
                if retryable.is_none()
                    && matches!(job.state, JobState::Failed(_) | JobState::Cancelled)
                {
                    retryable = Some(job.id);
                }
            }
            if active {
                continue;
            }
            if let Some(existing) = retryable {
                if let Some(job) = self.job(existing) {
                    job.held = paste.hold;
                    if paste.section.is_some() {
                        job.section = paste.section;
                    }
                    if let Some(profile) = paste.profile {
                        job.profile = profile;
                    }
                    job.pasted_route.clone_from(&paste.route);
                }
                self.retry_job(existing, None, fx);
                continue;
            }
            let id = JobId(self.next_id);
            self.next_id += 1;
            let profile = paste.profile.unwrap_or(match link.intent {
                Intent::Audio => ProfileKind::Audio,
                Intent::Video => self.settings.profile,
            });
            fx.push(Effect::Show(ViewUpdate::Added {
                id,
                url: link.url.to_string(),
                profile,
            }));
            self.jobs.push(Job {
                id,
                link,
                profile,
                section: paste.section,
                section_mode: SectionMode::Remote,
                state: JobState::Queued,
                resolved: None,
                plan: None,
                fetch_dir: None,
                fetched: None,
                cleaned: false,
                retries: 0,
                impersonate: false,
                held: paste.hold,
                route: paste.route.clone(),
                pasted_route: paste.route.clone(),
            });
        }
    }

    /// Starts a stopped job over on `route`, or on the route its paste asked for.
    fn retry_job(&mut self, id: JobId, route: Option<DownloadRoute>, fx: &mut Vec<Effect>) {
        let Some(job) = self.job(id) else {
            return;
        };
        // A running job keeps the input its step works from.
        if job.state.next(JobEvent::Retry).is_none() {
            return;
        }
        job.retries = 0;
        job.impersonate = false;
        job.cleaned = false;
        job.section_mode = SectionMode::Remote;
        job.resolved = None;
        job.plan = None;
        job.fetched = None;
        job.route = route.unwrap_or_else(|| job.pasted_route.clone());
        self.apply(id, JobEvent::Retry, fx);
    }

    /// Cancels or pauses a job, stopping its worker first when one runs.
    fn interrupt(&mut self, id: JobId, event: JobEvent, fx: &mut Vec<Effect>) {
        let running = self
            .job(id)
            .is_some_and(|job| job.state.running().is_some());
        if running {
            fx.push(Effect::Stop(id));
        }
        let changed = self.apply(id, event, fx);
        if changed && event == JobEvent::Cancel {
            if let Some(job) = self.job(id) {
                job.resolved = None;
                job.plan = None;
                job.fetched = None;
            }
            self.clean_job(id, fx);
        }
    }

    /// Once the last browser leaves, steps that run through one can't finish; they stop and fail
    /// at once instead of waiting out yt-dlp's retries.
    fn bridge_changed(&mut self, connected: bool, fx: &mut Vec<Effect>) {
        self.bridge_connected = connected;
        if connected {
            return;
        }
        let mode = self.settings.bridge;
        let stranded: Vec<JobId> = self
            .jobs
            .iter()
            .filter(|job| {
                matches!(job.state.running(), Some(Step::Probe | Step::Fetch))
                    && effective_route(mode, &job.route).is_browser()
            })
            .map(|job| job.id)
            .collect();
        for id in stranded {
            fx.push(Effect::Stop(id));
            self.apply(id, JobEvent::Fail(FailureKind::BridgeUnavailable), fx);
            let failure = Failure::new(
                FailureKind::BridgeUnavailable,
                "the browser extension disconnected",
            );
            fx.push(Effect::Show(ViewUpdate::Failed { id, failure }));
        }
    }

    fn clean_job(&mut self, id: JobId, fx: &mut Vec<Effect>) {
        let data = self.settings.data.clone();
        let Some(job) = self.job(id) else {
            return;
        };
        if job.cleaned || job.state == JobState::Done {
            return;
        }
        job.cleaned = true;
        let mut dirs = Vec::with_capacity(2);
        if let Some(dir) = job.fetch_dir.take() {
            dirs.push(dir);
        }
        dirs.push(data.join("jobs").join(id.0.to_string()));
        fx.push(Effect::Clean(id, dirs));
    }

    fn shutdown(&mut self, fx: &mut Vec<Effect>) {
        let ids: Vec<JobId> = self.jobs.iter().map(|j| j.id).collect();
        for id in ids {
            self.interrupt(id, JobEvent::Cancel, fx);
            self.clean_job(id, fx);
        }
    }

    fn apply(&mut self, id: JobId, event: JobEvent, fx: &mut Vec<Effect>) -> bool {
        let Some(job) = self.job(id) else {
            return false;
        };
        let Some(state) = job.state.next(event) else {
            return false;
        };
        job.state = state;
        fx.push(Effect::Show(ViewUpdate::State { id, state }));
        true
    }

    fn done(&mut self, id: JobId, outcome: Outcome, fx: &mut Vec<Effect>) {
        let machine = self.settings.machine;
        let height_cap = self.settings.height_cap;
        let mode = self.settings.bridge;
        let Some(job) = self.job(id) else {
            return;
        };
        // A step that finishes after a cancel or a pause has nothing to report.
        if job.state.running() != Some(outcome.step()) {
            return;
        }
        match outcome {
            Outcome::Probed(Ok(resolved)) => {
                let profile = job.profile;
                let fetch_section = job.section.filter(|_| cuts_remotely(job, mode));
                let planned = plan_fetch(
                    &resolved.info,
                    &profile.profile().with_cap(height_cap),
                    machine,
                    fetch_section,
                );
                let title = resolved.info.title.clone();
                let duration = resolved.info.duration;
                job.resolved = Some(resolved);
                match planned {
                    Ok(plan) => {
                        job.plan = Some(plan.clone());
                        let update = ViewUpdate::Planned {
                            id,
                            title,
                            profile,
                            duration,
                            plan,
                        };
                        fx.push(Effect::Show(update));
                    }
                    // A held job waits for another profile instead of failing.
                    Err(reason) if job.held => {
                        let update = ViewUpdate::NoPlan {
                            id,
                            title,
                            profile,
                            duration,
                            reason,
                        };
                        fx.push(Effect::Show(update));
                    }
                    Err(e) => {
                        let failure = Failure::new(FailureKind::NoFormat, e.to_string());
                        return self.fail(id, failure, fx);
                    }
                }
                self.apply(id, JobEvent::Finish(Step::Probe), fx);
            }
            Outcome::Fetched(Ok(file)) => {
                job.fetched = Some(file);
                self.apply(id, JobEvent::Finish(Step::Fetch), fx);
            }
            Outcome::Converted(Ok((file, size))) => {
                job.resolved = None;
                job.plan = None;
                job.fetched = None;
                self.apply(id, JobEvent::Finish(Step::Convert), fx);
                fx.push(Effect::Show(ViewUpdate::Finished { id, file, size }));
            }
            Outcome::Probed(Err(f)) | Outcome::Fetched(Err(f)) | Outcome::Converted(Err(f)) => {
                self.fail(id, f, fx);
            }
        }
    }

    /// Fails the running step, or sends the job back to the probe when the policy retries.
    fn fail(&mut self, id: JobId, failure: Failure, fx: &mut Vec<Effect>) {
        let mode = self.settings.bridge;
        let connected = self.bridge_connected;
        let Some(job) = self.job(id) else {
            return;
        };
        let fetching_section = job.state == JobState::Fetching
            && job.plan.as_ref().is_some_and(|plan| plan.section.is_some());
        let retry = if fetching_section
            && matches!(
                failure.kind,
                FailureKind::Expired | FailureKind::BotWall | FailureKind::ProxyError
            ) {
            // Section download uses ffmpeg directly; fall back to full stream and cut locally.
            job.section_mode = SectionMode::LocalTrim;
            true
        } else {
            match failure.kind {
                kind if falls_back_to_browser(kind, job, mode, connected) => {
                    job.route = DownloadRoute::Browser(None);
                    true
                }
                FailureKind::BotWall
                    if !job.impersonate && !effective_route(mode, &job.route).is_browser() =>
                {
                    job.impersonate = true;
                    true
                }
                FailureKind::Expired | FailureKind::Network if job.retries < MAX_RETRIES => {
                    job.retries += 1;
                    true
                }
                _ => false,
            }
        };
        self.apply(id, JobEvent::Fail(failure.kind), fx);
        if retry {
            self.apply(id, JobEvent::Retry, fx);
        } else {
            fx.push(Effect::Show(ViewUpdate::Failed { id, failure }));
        }
    }

    fn choices(&self) -> Effect {
        Effect::Save(Choices {
            dest: Some(self.settings.dest.clone()),
            profile: Some(self.settings.profile),
            tutorial: (self.settings.tutorial > 0).then_some(self.settings.tutorial),
            clipboard: (!self.settings.clipboard).then_some(false),
            close_to_tray: self.settings.close_to_tray.then_some(true),
            max_height: (self.settings.height_cap != HeightCap::Screen)
                .then_some(self.settings.height_cap),
            downloads: self.settings.downloads_override,
            proxy: (self.settings.proxy != ProxyMode::System).then(|| self.settings.proxy.clone()),
            browser: (self.settings.browser != BrowserChoice::None)
                .then(|| self.settings.browser.clone()),
            bridge: (self.settings.bridge != BridgeMode::Auto).then_some(self.settings.bridge),
            auto_update: (!self.settings.updates.auto_check).then_some(false),
            update_notifications: (!self.settings.updates.notify).then_some(false),
            telemetry: (!self.settings.telemetry).then_some(false),
            last_version: self.settings.last_version.clone(),
        })
    }

    fn set_preferences(&mut self, prefs: Preferences, fx: &mut Vec<Effect>) {
        let downloads = prefs.downloads.clamp(1, 4);
        let downloads_changed = usize::from(downloads) != self.settings.permits.fetches;
        let cap_changed = prefs.height_cap != self.settings.height_cap;
        let bridge_changed = prefs.bridge != self.settings.bridge;
        let net_changed = bridge_changed
            || prefs.proxy != self.settings.proxy
            || prefs.browser != self.settings.browser;
        let changed = downloads_changed
            || cap_changed
            || net_changed
            || prefs.clipboard != self.settings.clipboard
            || prefs.close_to_tray != self.settings.close_to_tray
            || prefs.updates != self.settings.updates
            || prefs.telemetry != self.settings.telemetry;
        if !changed {
            return;
        }
        self.settings.clipboard = prefs.clipboard;
        self.settings.close_to_tray = prefs.close_to_tray;
        self.settings.height_cap = prefs.height_cap;
        self.settings.proxy = prefs.proxy;
        self.settings.browser = prefs.browser;
        self.settings.bridge = prefs.bridge;
        self.settings.updates = prefs.updates;
        self.settings.telemetry = prefs.telemetry;
        if downloads_changed {
            self.settings.permits.fetches = usize::from(downloads);
            self.settings.downloads_override = Some(downloads);
        }
        if net_changed {
            fx.push(Effect::Network(NetworkConfig {
                proxy: self.settings.proxy.clone(),
                browser: self.settings.browser.clone(),
                bridge: self.settings.bridge,
            }));
        }
        fx.push(self.choices());
        if bridge_changed {
            // A planned fragment is cut remotely only on a direct route.
            let cut: Vec<JobId> = self
                .jobs
                .iter()
                .filter(|j| {
                    j.section.is_some()
                        && matches!(j.state, JobState::Ready | JobState::Paused(Waiting::Ready))
                })
                .map(|j| j.id)
                .collect();
            for id in cut {
                self.replan(id, fx);
            }
        }
        if cap_changed {
            let jobs: Vec<(JobId, ProfileKind)> = self
                .jobs
                .iter()
                .filter(|j| {
                    matches!(j.state, JobState::Ready | JobState::Paused(Waiting::Ready))
                        && j.profile
                            .profile()
                            .video
                            .is_some_and(|v| v.cap == HeightCap::Screen)
                })
                .map(|j| (j.id, j.profile))
                .collect();
            for (id, profile) in jobs {
                self.reprofile(id, profile, fx);
            }
        }
    }

    fn reprofile(&mut self, id: JobId, profile: ProfileKind, fx: &mut Vec<Effect>) {
        let Some(job) = self.job(id) else {
            return;
        };
        if !matches!(
            job.state,
            JobState::Queued
                | JobState::Probing
                | JobState::Ready
                | JobState::Paused(Waiting::Queued | Waiting::Ready)
        ) {
            return;
        }
        job.profile = profile;
        self.replan(id, fx);
    }

    fn resection(&mut self, id: JobId, section: Option<Section>, fx: &mut Vec<Effect>) {
        let Some(job) = self.job(id) else {
            return;
        };
        if !matches!(
            job.state,
            JobState::Queued
                | JobState::Probing
                | JobState::Ready
                | JobState::Paused(Waiting::Queued | Waiting::Ready)
        ) {
            return;
        }
        if job.section == section {
            return;
        }
        job.section = section;
        job.section_mode = SectionMode::Remote;
        self.replan(id, fx);
    }

    fn replan(&mut self, id: JobId, fx: &mut Vec<Effect>) {
        let machine = self.settings.machine;
        let height_cap = self.settings.height_cap;
        let mode = self.settings.bridge;
        let Some(job) = self.job(id) else {
            return;
        };
        let probed = matches!(
            job.state,
            JobState::Ready | JobState::Paused(Waiting::Ready)
        );
        let Some(resolved) = job.resolved.as_ref().filter(|_| probed) else {
            return;
        };
        let profile = job.profile;
        let title = resolved.info.title.clone();
        let duration = resolved.info.duration;
        let fetch_section = job.section.filter(|_| cuts_remotely(job, mode));
        let update = match plan_fetch(
            &resolved.info,
            &profile.profile().with_cap(height_cap),
            machine,
            fetch_section,
        ) {
            Ok(plan) => {
                job.plan = Some(plan.clone());
                ViewUpdate::Planned {
                    id,
                    title,
                    profile,
                    duration,
                    plan,
                }
            }
            Err(reason) => {
                job.plan = None;
                ViewUpdate::NoPlan {
                    id,
                    title,
                    profile,
                    duration,
                    reason,
                }
            }
        };
        fx.push(Effect::Show(update));
    }

    fn start_steps(&mut self, fx: &mut Vec<Effect>) {
        let offered: Vec<(JobId, JobState)> = self
            .jobs
            .iter()
            .filter(|j| !j.waits_for_start())
            .map(|j| (j.id, j.state))
            .collect();
        for (id, step) in schedule(&offered, self.settings.permits) {
            let task = self.task(id, step);
            self.apply(id, JobEvent::Start(step), fx);
            if let Some(task) = task {
                fx.push(Effect::Start(id, task));
            } else {
                self.fail(id, Failure::internal(format!("no input for {step:?}")), fx);
            }
        }
    }

    fn task(&mut self, id: JobId, step: Step) -> Option<Task> {
        let data = self.settings.data.clone();
        let dest = self.settings.dest.clone();
        let mode = self.settings.bridge;
        let job = self.job(id)?;
        let route = effective_route(mode, &job.route);
        let name = id.0.to_string();
        let probe_dir = data.join("jobs").join(&name);
        // One folder per job, with no shared parent left behind in the destination.
        let fetch_dir = dest.join(format!(".pastegrab-{name}"));
        let task = match step {
            Step::Probe => Task::Probe(ProbeTask {
                link: job.link.clone(),
                work_dir: probe_dir,
                impersonate: job.impersonate,
                route,
            }),
            Step::Fetch => {
                let plan = job.plan.clone()?;
                let source = job.resolved.as_ref()?.source.clone();
                job.fetch_dir = Some(fetch_dir.clone());
                Task::Fetch(FetchTask {
                    plan,
                    source,
                    work_dir: fetch_dir,
                    route,
                })
            }
            Step::Convert => {
                let resolved = job.resolved.as_ref()?;
                let fetch_dir = job.fetch_dir.clone().unwrap_or(fetch_dir);
                // A plan that didn't cut the fragment while fetching leaves the cut to ffmpeg.
                let cut_while_fetching = job.plan.as_ref().is_some_and(|p| p.section.is_some());
                let trim = job
                    .section
                    .filter(|_| !cut_while_fetching)
                    .map(|section| Trim {
                        start: section.start(),
                        length: section.length(),
                    });
                Task::Convert(ConvertTask {
                    file: job.fetched.clone()?,
                    profile: job.profile,
                    title: resolved.info.title.clone(),
                    fallback: job.link.id.clone().unwrap_or_else(|| "video".to_owned()),
                    duration: resolved.info.duration,
                    dest,
                    trim,
                    cleanup: vec![fetch_dir, probe_dir],
                })
            }
        };
        Some(task)
    }
}

/// The route a step takes: «Всегда» sends every step through a browser and «Выключено» none.
fn effective_route(mode: BridgeMode, route: &DownloadRoute) -> DownloadRoute {
    match mode {
        BridgeMode::Auto => route.clone(),
        BridgeMode::Always if route.is_browser() => route.clone(),
        BridgeMode::Always => DownloadRoute::Browser(None),
        BridgeMode::Off => DownloadRoute::Direct,
    }
}

/// Whether yt-dlp cuts the fragment while fetching. Through a browser the whole stream comes in
/// and ffmpeg cuts it locally, since ffmpeg on the network would bypass the browser.
fn cuts_remotely(job: &Job, mode: BridgeMode) -> bool {
    job.section_mode == SectionMode::Remote && !effective_route(mode, &job.route).is_browser()
}

/// «Авто» tries a connected browser once when the site blocks the country, wants an account or
/// a human, or refuses yt-dlp's client; impersonation is the next try only without a browser.
fn falls_back_to_browser(kind: FailureKind, job: &Job, mode: BridgeMode, connected: bool) -> bool {
    let blocked = match kind {
        FailureKind::GeoBlocked
        | FailureKind::NeedsLogin
        | FailureKind::BotCheck
        | FailureKind::BotWall => true,
        // A site the provider blocks fails like a dead network, so the browser's VPN gets its turn
        // once the plain retries are spent.
        FailureKind::Network => job.retries >= MAX_RETRIES,
        _ => false,
    };
    blocked && mode == BridgeMode::Auto && connected && !job.route.is_browser()
}
