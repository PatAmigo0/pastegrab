//! The board in the person's words.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::time::Duration;

use pastegrab_app::board::Row;
use pastegrab_app::ports::{Phase, Progress};
use pastegrab_app::tutorial::Prompt;
use pastegrab_domain::job::{FailureKind, JobState};
use pastegrab_domain::network::{BridgeMode, extract_geo_countries, redact_secrets};
use pastegrab_domain::plan::{PlanError, Section, parse_timecode};
use pastegrab_domain::profile::{Container, ProfileKind};
use pastegrab_i18n::{Failures, Strings};

const SEPARATOR: &str = " · ";

/// Primary title shown on line 1 of the file column.
pub(crate) fn row_title(row: &Row) -> Cow<'_, str> {
    if let Some(title) = &row.title
        && !title.trim().is_empty()
    {
        return Cow::Borrowed(title.as_str());
    }
    Cow::Owned(readable_url(&row.url))
}

/// Secondary metadata line shown under the title: site, length, format and size.
pub(crate) fn write_row_subtitle(out: &mut String, row: &Row, s: &Strings) {
    out.clear();
    out.push_str(host(&row.url));
    if let Some(secs) = row.duration {
        out.push_str(SEPARATOR);
        out.push_str(&(s.duration)(secs));
    }
    out.push_str(SEPARATOR);
    out.push_str(profile_badge(row.profile));
    if let Some(bytes) = row.file_size {
        out.push_str(SEPARATOR);
        out.push_str(&(s.exact_size)(bytes));
    } else if let Some(bytes) = row.plan.as_ref().and_then(|p| p.expected_bytes) {
        out.push_str(SEPARATOR);
        out.push_str(&(s.size)(bytes));
    }
}

/// The state column's primary line (also exposed to screen readers).
pub(crate) fn state<'a>(row: &Row, s: &'a Strings) -> Cow<'a, str> {
    let states = &s.states;
    match row.state {
        JobState::Queued => Cow::Borrowed(states.queued),
        JobState::Probing => Cow::Borrowed(states.probing),
        JobState::Ready => match (
            row.no_plan,
            row.plan.as_ref().and_then(|p| p.expected_bytes),
        ) {
            (Some(reason), _) => Cow::Borrowed(no_plan(reason, s)),
            (None, Some(bytes)) => Cow::Owned(format!("{}, {}", states.ready, (s.size)(bytes))),
            (None, None) => Cow::Borrowed(states.ready),
        },
        JobState::Fetching | JobState::Fetched | JobState::Converting => running(row, s),
        JobState::Done => Cow::Borrowed(states.done),
        JobState::Paused(_) => Cow::Borrowed(states.paused),
        JobState::Cancelled => Cow::Borrowed(states.cancelled),
        JobState::Failed(kind) => Cow::Borrowed(failure(kind, s)),
    }
}

/// Secondary hint line in the state column when no progress bar is drawn.
pub(crate) fn state_subline<'a>(row: &'a Row, s: &'a Strings) -> Option<Cow<'a, str>> {
    match row.state {
        JobState::Ready => Some(Cow::Borrowed(match row.no_plan {
            Some(reason) => no_plan(reason, s),
            None => s.ready_hint,
        })),
        JobState::Done => row
            .file
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|name| name.to_string_lossy()),
        JobState::Failed(kind) => Some(Cow::Borrowed(failure_hint(kind, s))),
        _ => None,
    }
}

fn running<'a>(row: &Row, s: &'a Strings) -> Cow<'a, str> {
    let states = &s.states;
    let Some((phase, progress)) = row.progress else {
        return Cow::Borrowed(if row.state == JobState::Converting {
            states.converting
        } else {
            states.downloading
        });
    };
    let word = match phase {
        Phase::Download => states.downloading,
        Phase::Merge => return Cow::Borrowed(states.merging),
        Phase::Convert => states.converting,
    };
    let Some(percent) = percent(progress) else {
        return Cow::Borrowed(word);
    };
    let mut text = match progress
        .speed
        .filter(|&speed| phase == Phase::Download && speed > 0)
    {
        Some(speed) => format!("{word} {percent}%, {}", (s.speed)(speed)),
        None => format!("{word} {percent}%"),
    };
    if phase == Phase::Download
        && let Some(eta) = progress
            .eta
            .filter(|&secs| secs > 0)
            .and_then(|secs| u32::try_from(secs).ok())
    {
        text.push_str(SEPARATOR);
        text.push_str(&(s.duration)(eta));
    }
    Cow::Owned(text)
}

fn percent(progress: Progress) -> Option<u64> {
    let total = progress.total.filter(|&total| total > 0)?;
    Some((progress.done.saturating_mul(100) / total).min(100))
}

/// The line under the card's title: site, length and size, or why the profile finds nothing.
pub(crate) fn card_detail(row: &Row, s: &Strings) -> String {
    if let Some(reason) = row.no_plan {
        return no_plan(reason, s).into();
    }
    let mut parts = vec![host(&row.url).to_owned()];
    parts.extend(row.duration.map(s.duration));
    parts.extend(row.plan.as_ref().and_then(|p| p.expected_bytes).map(s.size));
    parts.join(SEPARATOR)
}

/// The card's title: the newest waiting video, and how many more wait with it.
pub(crate) fn card_title(waiting: &[&Row], s: &Strings) -> String {
    match waiting {
        [] => String::new(),
        [row] => row.name().into(),
        [row, rest @ ..] => format!("{}, {}", row.name(), (s.more)(rest.len())),
    }
}

/// What the tray says about a job that ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Notice {
    pub(crate) title: &'static str,
    pub(crate) body: String,
    pub(crate) failed: bool,
}

/// The tray notice for a job whose file is in place or that failed for good; a failure the
/// queue retries never reaches the row.
pub(crate) fn notice(row: &Row, s: &Strings) -> Option<Notice> {
    if let Some(stop) = &row.failure {
        return Some(Notice {
            title: s.notices.failed,
            body: format!("{}\n{}", row.name(), failure(stop.kind, s)),
            failed: true,
        });
    }
    row.file.as_ref().map(|_| Notice {
        title: s.notices.done,
        body: row.name().to_owned(),
        failed: false,
    })
}

pub(crate) const fn failure(kind: FailureKind, s: &Strings) -> &'static str {
    pick_failure(kind, &s.failures)
}

pub(crate) const fn failure_hint(kind: FailureKind, s: &Strings) -> &'static str {
    pick_failure(kind, &s.failure_hints)
}

pub(crate) const fn failure_advice(kind: FailureKind, s: &Strings) -> &'static str {
    pick_failure(kind, &s.failure_dialog.advice)
}

/// Whether opening Settings (proxy or browser login) can help resolve `kind`.
pub(crate) const fn failure_suggests_settings(kind: FailureKind) -> bool {
    matches!(
        kind,
        FailureKind::GeoBlocked
            | FailureKind::ProxyError
            | FailureKind::BridgeUnavailable
            | FailureKind::Network
            | FailureKind::BotWall
            | FailureKind::BotCheck
            | FailureKind::NeedsLogin
            | FailureKind::EngineOutdated
    )
}

/// Whether a browser's VPN or login can get past `kind`, which makes «Скачать через браузер»
/// worth offering while a browser is connected and `mode` allows it.
pub(crate) const fn failure_offers_browser(kind: FailureKind, mode: BridgeMode) -> bool {
    match mode {
        BridgeMode::Off => false,
        BridgeMode::Auto | BridgeMode::Always => matches!(
            kind,
            FailureKind::GeoBlocked
                | FailureKind::NeedsLogin
                | FailureKind::BotWall
                | FailureKind::BotCheck
                | FailureKind::Network
                | FailureKind::ProxyError
                | FailureKind::BridgeUnavailable
        ),
    }
}

/// Builds a credential-scrubbed diagnostic report for a failed job.
pub(crate) fn failure_report(version: &str, row: &Row, recent_log: &str) -> String {
    let mut out = format!("pastegrab {version}\nURL: {}\n", redact_secrets(&row.url));
    if let Some(stop) = &row.failure {
        let _ = writeln!(out, "Failure: {:?}", stop.kind);
        if let Some(countries) = extract_geo_countries(&stop.detail) {
            let _ = writeln!(out, "Available in: {countries}");
        }
        out.push_str("\n--- Tool output ---\n");
        out.push_str(&redact_secrets(&stop.detail));
        out.push('\n');
    }
    if !recent_log.trim().is_empty() {
        out.push_str("\n--- Recent log ---\n");
        out.push_str(&redact_secrets(recent_log));
        out.push('\n');
    }
    out
}

const fn pick_failure(kind: FailureKind, table: &Failures) -> &'static str {
    match kind {
        FailureKind::EngineOutdated => table.engine_outdated,
        FailureKind::BotWall => table.bot_wall,
        FailureKind::BotCheck => table.bot_check,
        FailureKind::NeedsLogin => table.needs_login,
        FailureKind::Unavailable => table.unavailable,
        FailureKind::GeoBlocked => table.geo_blocked,
        FailureKind::DrmProtected => table.drm_protected,
        FailureKind::ProxyError => table.proxy_error,
        FailureKind::BridgeUnavailable => table.bridge_unavailable,
        FailureKind::NotStarted => table.not_started,
        FailureKind::Unsupported => table.unsupported,
        FailureKind::Expired => table.expired,
        FailureKind::Network => table.network,
        FailureKind::DiskFull => table.disk_full,
        FailureKind::ToolBroken => table.tool_broken,
        FailureKind::NoFormat => table.no_format,
        FailureKind::Internal => table.internal,
    }
}

const fn no_plan(reason: PlanError, s: &Strings) -> &'static str {
    match reason {
        PlanError::NoUsableFormat => s.no_plan.no_usable_format,
        PlanError::NoVideo => s.no_plan.no_video,
        PlanError::NoAudio => s.no_plan.no_audio,
    }
}

/// Parses the preview card's "from" and "to" fragment inputs for a video of optional `duration`
/// seconds. Returns `Ok(None)` when both inputs are empty, `Ok(Some(section))` for a valid range,
/// or `Err(())` when syntax or ordering is invalid.
pub(crate) fn parse_fragment(
    from: &str,
    to: &str,
    duration: Option<u32>,
) -> Result<Option<Section>, ()> {
    let from = from.trim();
    let to = to.trim();
    if from.is_empty() && to.is_empty() {
        return Ok(None);
    }
    let start = if from.is_empty() {
        Duration::ZERO
    } else {
        parse_timecode(from).ok_or(())?
    };
    let end = if to.is_empty() {
        Duration::from_secs(u64::from(duration.ok_or(())?))
    } else {
        parse_timecode(to).ok_or(())?
    };
    Section::new(start, end).map(Some).ok_or(())
}

/// The body text for a tutorial step.
pub(crate) const fn tutorial_prompt(prompt: Prompt, s: &Strings) -> &'static str {
    let steps = &s.tutorial.steps;
    match prompt {
        Prompt::Clipboard => steps[0],
        Prompt::Paste => steps[1],
        Prompt::Choose => steps[2],
        Prompt::List => steps[3],
        Prompt::Folder => steps[4],
    }
}

const fn profile_badge(kind: ProfileKind) -> &'static str {
    if matches!(kind, ProfileKind::Analysis) {
        return "MP4 · Для анализа";
    }
    match kind.profile().container {
        Container::Mp4 => "MP4",
        Container::Mkv => "MKV",
        Container::M4a => "M4A",
        Container::Mp3 => "MP3",
    }
}

fn readable_url(url: &str) -> String {
    let site = host(url);
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let path = rest
        .split_once('/')
        .map_or("", |(_, path)| path)
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim_matches('/');
    let slug = path.rsplit('/').find(|seg| !seg.is_empty());
    match slug {
        Some(seg) if seg != "watch" && seg != "video" => {
            let pretty = seg.replace(['-', '_'], " ");
            format!("{site}{SEPARATOR}{pretty}")
        }
        _ => url.to_owned(),
    }
}

fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.strip_prefix("www.").unwrap_or(host)
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::path::PathBuf;

    use pastegrab_app::Failure;
    use pastegrab_app::board::Row;
    use pastegrab_app::ports::{Phase, Progress};
    use pastegrab_app::tutorial::STEPS;
    use pastegrab_domain::job::{FailureKind, JobId, JobState};
    use pastegrab_domain::media::FormatId;
    use pastegrab_domain::network::BridgeMode;
    use pastegrab_domain::plan::{FetchPlan, PlanError};
    use pastegrab_domain::profile::ProfileKind;
    use pastegrab_i18n::RU;

    use super::{
        card_detail, card_title, failure_offers_browser, failure_report, notice, parse_fragment,
        row_title, state, state_subline, tutorial_prompt, write_row_subtitle,
    };

    fn row_subtitle(row: &Row, s: &pastegrab_i18n::Strings) -> String {
        let mut out = String::new();
        write_row_subtitle(&mut out, row, s);
        out
    }

    fn row(state: JobState) -> Row {
        Row {
            id: JobId(1),
            url: "https://www.youtube.com/watch?v=AbC123xyz_0".into(),
            profile: ProfileKind::Video,
            title: Some("Забег на 100 метров".into()),
            duration: Some(9664),
            state,
            plan: Some(FetchPlan {
                format_ids: FormatId::parse("18").into_iter().collect(),
                merge_into: None,
                section: None,
                expected_bytes: Some(1_830_000_000),
                encodes_video: false,
            }),
            no_plan: None,
            progress: None,
            file: None,
            file_size: None,
            failure: None,
        }
    }

    #[test]
    fn states_read_as_plain_words() {
        assert_eq!(
            state(&row(JobState::Ready), &RU),
            "Готово к загрузке, около 1,8 ГБ"
        );
        let mut fetching = row(JobState::Fetching);
        fetching.progress = Some((
            Phase::Download,
            Progress {
                done: 450,
                total: Some(1000),
                speed: Some(2_150_000),
                eta: Some(40),
            },
        ));
        assert_eq!(state(&fetching, &RU), "Загрузка 45%, 2,1 МБ/с · 0:40");
        // Between two HLS segments yt-dlp reports no speed, which isn't a stall.
        fetching.progress = Some((
            Phase::Download,
            Progress {
                done: 450,
                total: Some(1000),
                speed: Some(0),
                eta: None,
            },
        ));
        assert_eq!(state(&fetching, &RU), "Загрузка 45%");
        assert_eq!(state(&row(JobState::Converting), &RU), "Конвертация");
        let geo = row(JobState::Failed(FailureKind::GeoBlocked));
        assert_eq!(state(&geo, &RU), "Видео закрыто для вашей страны");
        assert_eq!(
            state_subline(&geo, &RU).as_deref(),
            Some("Повторите через браузер с VPN")
        );
        let lost = row(JobState::Failed(FailureKind::BridgeUnavailable));
        assert_eq!(state(&lost, &RU), "Нет связи с браузером");
        assert_eq!(
            state_subline(&lost, &RU).as_deref(),
            Some("Откройте браузер с расширением")
        );
    }

    #[test]
    fn a_browser_is_offered_where_its_vpn_or_login_can_help() {
        for kind in [
            FailureKind::GeoBlocked,
            FailureKind::NeedsLogin,
            FailureKind::BotWall,
            FailureKind::BotCheck,
            FailureKind::Network,
            FailureKind::ProxyError,
            FailureKind::BridgeUnavailable,
        ] {
            assert!(
                failure_offers_browser(kind, BridgeMode::Auto),
                "{kind:?} in Auto"
            );
            assert!(
                failure_offers_browser(kind, BridgeMode::Always),
                "{kind:?} in Always"
            );
            assert!(
                !failure_offers_browser(kind, BridgeMode::Off),
                "{kind:?} in Off"
            );
        }
        for kind in [
            FailureKind::DrmProtected,
            FailureKind::DiskFull,
            FailureKind::NoFormat,
            FailureKind::Unsupported,
        ] {
            assert!(!failure_offers_browser(kind, BridgeMode::Auto), "{kind:?}");
        }
    }

    #[test]
    fn row_title_and_subtitle_format_cleanly() {
        let mut unprobed = row(JobState::Failed(FailureKind::GeoBlocked));
        unprobed.title = None;
        unprobed.url = "https://olympics.com/ru/video/best-of-slavomir-knazovicky".into();
        unprobed.duration = None;
        unprobed.plan = None;
        assert_eq!(
            row_title(&unprobed),
            "olympics.com · best of slavomir knazovicky"
        );
        assert_eq!(row_subtitle(&unprobed, &RU), "olympics.com · MP4");

        let mut done = row(JobState::Done);
        done.file = Some(PathBuf::from("C:\\Videos\\Забег.mp4"));
        done.file_size = Some(64_000_000);
        assert!(matches!(
            row_title(&done),
            Cow::Borrowed("Забег на 100 метров")
        ));
        assert!(matches!(state(&done, &RU), Cow::Borrowed("Готово")));
        assert!(matches!(state_subline(&done, &RU), Some(Cow::Borrowed(_))));
        assert_eq!(
            row_subtitle(&done, &RU),
            "youtube.com · 2:41:04 · MP4 · 64 МБ"
        );
    }

    #[test]
    fn failure_report_scrubs_proxy_credentials() {
        let mut failed = row(JobState::Failed(FailureKind::ProxyError));
        failed.failure = Some(Failure::new(
            FailureKind::ProxyError,
            "ERROR: proxy http://user:topsecret@127.0.0.1:8080 failed",
        ));
        let report = failure_report(
            "0.4.0",
            &failed,
            "Proxy map: {'http': 'http://a:b@1.2.3.4'}",
        );
        assert!(!report.contains("topsecret"));
        assert!(!report.contains("a:b"));
        assert!(report.contains("pastegrab 0.4.0"));
        assert!(report.contains("ProxyError"));
    }

    #[test]
    fn the_card_names_site_length_and_size() {
        let ready = row(JobState::Ready);
        assert_eq!(
            card_detail(&ready, &RU),
            "youtube.com · 2:41:04 · около 1,8 ГБ"
        );
        let mut silent = row(JobState::Ready);
        silent.no_plan = Some(PlanError::NoAudio);
        assert_eq!(card_detail(&silent, &RU), "В этом видео нет звука");
        let other = row(JobState::Ready);
        assert_eq!(
            card_title(&[&ready, &other, &other], &RU),
            "Забег на 100 метров, и ещё 2"
        );
    }

    #[test]
    fn a_placed_file_or_a_final_failure_makes_a_notice_and_a_running_job_none() {
        let mut finished = row(JobState::Done);
        finished.file = Some(PathBuf::from("C:\\Videos\\Забег.mp4"));
        let done = notice(&finished, &RU).expect("a notice");
        assert_eq!(done.title, "Видео скачано");
        assert_eq!(done.body, "Забег на 100 метров");
        assert!(!done.failed);
        let mut stopped = row(JobState::Failed(FailureKind::Network));
        stopped.failure = Some(Failure::new(FailureKind::Network, "connection reset"));
        let failed = notice(&stopped, &RU).expect("a notice");
        assert_eq!(failed.title, "Видео не скачалось");
        assert_eq!(failed.body, "Забег на 100 метров\nНет связи с сайтом");
        assert!(failed.failed);
        assert_eq!(
            notice(&row(JobState::Failed(FailureKind::Network)), &RU),
            None
        );
    }

    #[test]
    fn every_tutorial_step_maps_to_non_empty_text() {
        for (i, step) in STEPS.iter().enumerate() {
            assert_eq!(tutorial_prompt(step.prompt, &RU), RU.tutorial.steps[i]);
            assert_ne!(tutorial_prompt(step.prompt, &RU), "");
        }
    }

    #[test]
    fn parse_fragment_handles_empty_half_open_and_invalid_ranges() {
        assert_eq!(parse_fragment("", "", Some(600)), Ok(None));
        let half_start = parse_fragment("", "1:30", None).expect("valid");
        assert_eq!(half_start.map(|s| s.length().as_secs()), Some(90));
        let half_end = parse_fragment("1:00", "", Some(180)).expect("valid");
        assert_eq!(half_end.map(|s| s.length().as_secs()), Some(120));
        assert!(parse_fragment("1:00", "", None).is_err());
        assert!(parse_fragment("2:00", "1:00", Some(300)).is_err());
        assert!(parse_fragment("abc", "1:00", Some(300)).is_err());
    }
}
