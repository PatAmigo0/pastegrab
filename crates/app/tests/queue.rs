//! The queue's decisions, driven input by input without threads.

use std::path::PathBuf;

use pastegrab_app::Failure;
use pastegrab_app::ports::{Choices, Resolved, Source, ViewUpdate};
use pastegrab_app::queue::{
    Effect, Input, Outcome, Paste, Preferences, Queue, Settings, Task, UpdatePrefs,
};
use pastegrab_domain::job::{FailureKind, JobId, JobState, Permits, Step};
use pastegrab_domain::media::{Format, Protocol, VideoCodec, VideoStream};
use pastegrab_domain::network::{BrowserChoice, NetworkConfig, ProxyMode, ProxyUrl};
use pastegrab_domain::plan::{Machine, PlanError, Section, Trim};
use pastegrab_domain::profile::{HeightCap, ProfileKind};
use pastegrab_testkit::media;

fn queue() -> Queue {
    Queue::new(Settings {
        profile: ProfileKind::Video,
        machine: Machine { screen_height: 768 },
        dest: PathBuf::from("/videos"),
        data: PathBuf::from("/data"),
        permits: Permits::DEFAULT,
        tutorial: 0,
        clipboard: true,
        close_to_tray: false,
        height_cap: HeightCap::Screen,
        downloads_override: None,
        proxy: ProxyMode::System,
        browser: BrowserChoice::None,
        updates: UpdatePrefs::default(),
        telemetry: true,
        last_version: None,
    })
}

fn paste(text: &str) -> Input {
    Input::Paste(Paste {
        text: text.into(),
        profile: None,
        section: None,
        hold: false,
    })
}

fn resolved(title: &str) -> Resolved {
    Resolved {
        info: media(title),
        source: Source::Engine {
            info_json: PathBuf::from("/data/jobs/1/probe.info.json"),
            impersonate: false,
        },
    }
}

fn started(fx: &[Effect]) -> Vec<(JobId, Step)> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::Start(id, task) => Some((*id, task.step())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_paste_starts_two_probes_and_queues_the_third() {
    let mut q = queue();
    let fx = q.handle(paste(
        "https://youtu.be/AAAAAAAAAAA https://youtu.be/BBBBBBBBBBB https://youtu.be/CCCCCCCCCCC",
    ));
    assert_eq!(
        started(&fx),
        [(JobId(1), Step::Probe), (JobId(2), Step::Probe)]
    );
    assert_eq!(q.states()[2], (JobId(3), JobState::Queued));
}

#[test]
fn a_job_walks_from_probe_to_done() {
    let mut q = queue();
    q.handle(paste("https://youtu.be/AAAAAAAAAAA"));
    let fx = q.handle(Input::Done(JobId(1), Outcome::Probed(Ok(resolved("Race")))));
    assert!(
        fx.iter().any(
            |e| matches!(e, Effect::Show(ViewUpdate::Planned { title, .. }) if title == "Race")
        )
    );
    let fetch = fx.iter().find_map(|e| match e {
        Effect::Start(_, Task::Fetch(t)) => Some(t.clone()),
        _ => None,
    });
    let fetch = fetch.expect("a fetch starts");
    assert_eq!(fetch.plan.selector(), "136+140");
    assert_eq!(fetch.work_dir, PathBuf::from("/videos/.pastegrab-1"));

    let fx = q.handle(Input::Done(
        JobId(1),
        Outcome::Fetched(Ok(PathBuf::from("/videos/.pastegrab-1/AAAAAAAAAAA.mp4"))),
    ));
    let convert = fx.iter().find_map(|e| match e {
        Effect::Start(_, Task::Convert(t)) => Some(t.clone()),
        _ => None,
    });
    let convert = convert.expect("a conversion starts");
    assert_eq!(convert.title, "Race");
    assert_eq!(convert.fallback, "AAAAAAAAAAA");

    let fx = q.handle(Input::Done(
        JobId(1),
        Outcome::Converted(Ok((PathBuf::from("/videos/Race.mp4"), Some(12_345)))),
    ));
    assert!(fx.contains(&Effect::Show(ViewUpdate::Finished {
        id: JobId(1),
        file: PathBuf::from("/videos/Race.mp4"),
        size: Some(12_345),
    })));
    assert!(q.is_idle());
}

#[test]
fn a_bot_wall_retries_once_with_impersonation() {
    let mut q = queue();
    q.handle(paste("https://olympics.com/ru/video/some-race"));
    let wall = Failure::new(FailureKind::BotWall, "HTTP Error 403");
    let fx = q.handle(Input::Done(JobId(1), Outcome::Probed(Err(wall.clone()))));
    let retry = fx.iter().find_map(|e| match e {
        Effect::Start(_, Task::Probe(t)) => Some(t.impersonate),
        _ => None,
    });
    assert_eq!(retry, Some(true));
    let fx = q.handle(Input::Done(JobId(1), Outcome::Probed(Err(wall))));
    assert_eq!(started(&fx), []);
    assert_eq!(q.states()[0].1, JobState::Failed(FailureKind::BotWall));
}

#[test]
fn a_cancel_stops_the_worker_and_its_late_result_is_ignored() {
    let mut q = queue();
    q.handle(paste("https://youtu.be/AAAAAAAAAAA"));
    let fx = q.handle(Input::Cancel(JobId(1)));
    assert_eq!(fx[0], Effect::Stop(JobId(1)));
    assert!(fx.contains(&Effect::Clean(
        JobId(1),
        vec![PathBuf::from("/data/jobs/1")]
    )));
    let fx = q.handle(Input::Done(JobId(1), Outcome::Probed(Ok(resolved("Race")))));
    assert_eq!(fx, []);
    assert_eq!(q.states()[0].1, JobState::Cancelled);
}

#[test]
fn cancelling_a_fetch_cleans_its_original_folder_and_done_jobs_stay_untouched() {
    let mut q = queue();
    q.handle(paste("https://youtu.be/AAAAAAAAAAA"));
    q.handle(Input::Done(JobId(1), Outcome::Probed(Ok(resolved("Race")))));
    q.handle(Input::Dest(PathBuf::from("/elsewhere")));
    let fx = q.handle(Input::Cancel(JobId(1)));
    assert_eq!(fx[0], Effect::Stop(JobId(1)));
    assert!(fx.contains(&Effect::Clean(
        JobId(1),
        vec![
            PathBuf::from("/videos/.pastegrab-1"),
            PathBuf::from("/data/jobs/1"),
        ],
    )));

    let mut q = queue();
    q.handle(paste("https://youtu.be/AAAAAAAAAAA"));
    q.handle(Input::Done(JobId(1), Outcome::Probed(Ok(resolved("Race")))));
    q.handle(Input::Done(
        JobId(1),
        Outcome::Fetched(Ok(PathBuf::from("/videos/.pastegrab-1/a.mp4"))),
    ));
    q.handle(Input::Done(
        JobId(1),
        Outcome::Converted(Ok((PathBuf::from("/videos/Race.mp4"), None))),
    ));
    assert_eq!(q.handle(Input::Cancel(JobId(1))), []);
}

#[test]
fn shutdown_stops_active_jobs_and_cleans_unfinished_folders() {
    let mut q = queue();
    q.handle(paste(
        "https://youtu.be/AAAAAAAAAAA https://youtu.be/BBBBBBBBBBB",
    ));
    q.handle(Input::Done(JobId(1), Outcome::Probed(Ok(resolved("One")))));
    let full = Failure::new(FailureKind::DiskFull, "no space");
    q.handle(Input::Done(JobId(2), Outcome::Probed(Err(full))));

    let fx = q.handle(Input::Shutdown);
    assert!(fx.contains(&Effect::Stop(JobId(1))));
    assert!(fx.contains(&Effect::Clean(
        JobId(1),
        vec![
            PathBuf::from("/videos/.pastegrab-1"),
            PathBuf::from("/data/jobs/1"),
        ],
    )));
    assert!(fx.contains(&Effect::Clean(
        JobId(2),
        vec![PathBuf::from("/data/jobs/2")],
    )));
    assert_eq!(started(&fx), []);
    assert_eq!(
        q.states(),
        [
            (JobId(1), JobState::Cancelled),
            (JobId(2), JobState::Failed(FailureKind::DiskFull)),
        ]
    );
    // A second shutdown does not emit duplicate cleanups.
    assert_eq!(q.handle(Input::Shutdown), []);
}

#[test]
fn a_profile_that_finds_nothing_fails_the_job() {
    let mut q = queue();
    q.handle(Input::Paste(Paste {
        text: "https://youtu.be/AAAAAAAAAAA".into(),
        profile: Some(ProfileKind::Video),
        section: None,
        hold: false,
    }));
    let mut sound_only = resolved("Track");
    sound_only.info.formats.retain(|f| f.video.is_none());
    q.handle(Input::Done(JobId(1), Outcome::Probed(Ok(sound_only))));
    assert_eq!(q.states()[0].1, JobState::Failed(FailureKind::NoFormat));
}

#[test]
fn text_without_links_says_so_and_duplicates_are_skipped() {
    let mut q = queue();
    assert_eq!(
        q.handle(paste("просто текст")),
        [Effect::Show(ViewUpdate::NoLinks)]
    );
    q.handle(paste("https://youtu.be/AAAAAAAAAAA"));
    q.handle(paste("https://www.youtube.com/watch?v=AAAAAAAAAAA"));
    assert_eq!(q.states().len(), 1);
}

fn held(text: &str) -> Input {
    Input::Paste(Paste {
        text: text.into(),
        profile: None,
        section: None,
        hold: true,
    })
}

fn planned(fx: &[Effect]) -> Option<String> {
    fx.iter().find_map(|e| match e {
        Effect::Show(ViewUpdate::Planned { plan, .. }) => Some(plan.selector()),
        _ => None,
    })
}

#[test]
fn a_held_job_waits_after_its_probe_until_start() {
    let mut q = queue();
    q.handle(held("https://youtu.be/AAAAAAAAAAA"));
    let fx = q.handle(Input::Done(JobId(1), Outcome::Probed(Ok(resolved("Race")))));
    assert_eq!(started(&fx), []);
    assert_eq!(q.states()[0].1, JobState::Ready);
    assert!(q.is_idle());
    let fx = q.handle(Input::Start(JobId(1)));
    assert_eq!(started(&fx), [(JobId(1), Step::Fetch)]);
}

#[test]
fn another_profile_plans_again_from_the_same_probe() {
    let mut q = queue();
    q.handle(held("https://youtu.be/AAAAAAAAAAA"));
    q.handle(Input::Done(JobId(1), Outcome::Probed(Ok(resolved("Race")))));
    let fx = q.handle(Input::Profile(JobId(1), ProfileKind::Audio));
    assert_eq!(started(&fx), [], "no second probe");
    assert_eq!(planned(&fx).as_deref(), Some("140"));
}

#[test]
fn a_profile_the_source_cannot_meet_keeps_a_held_job_waiting() {
    let mut q = queue();
    q.handle(held("https://youtu.be/AAAAAAAAAAA"));
    let mut silent = resolved("Race");
    silent.info.formats.retain(|f| f.audio.is_none());
    q.handle(Input::Done(JobId(1), Outcome::Probed(Ok(silent))));
    let fx = q.handle(Input::Profile(JobId(1), ProfileKind::Audio));
    assert!(fx.iter().any(|e| matches!(
        e,
        Effect::Show(ViewUpdate::NoPlan {
            reason: PlanError::NoAudio,
            ..
        })
    )));
    let fx = q.handle(Input::Start(JobId(1)));
    assert_eq!(started(&fx), [], "nothing to download yet");
    let fx = q.handle(Input::Profile(JobId(1), ProfileKind::Video));
    assert_eq!(planned(&fx).as_deref(), Some("136"));
    assert_eq!(started(&fx), [(JobId(1), Step::Fetch)]);
}

#[test]
fn another_folder_applies_to_fetches_that_start_after_it() {
    let mut q = queue();
    q.handle(paste("https://youtu.be/AAAAAAAAAAA"));
    q.handle(Input::Dest(PathBuf::from("/elsewhere")));
    let fx = q.handle(Input::Done(JobId(1), Outcome::Probed(Ok(resolved("Race")))));
    let work = fx.iter().find_map(|e| match e {
        Effect::Start(_, Task::Fetch(t)) => Some(t.work_dir.clone()),
        _ => None,
    });
    assert_eq!(work, Some(PathBuf::from("/elsewhere/.pastegrab-1")));
}

#[test]
fn a_new_folder_or_default_profile_is_saved_once() {
    let mut q = queue();
    let saved = Effect::Save(Choices {
        dest: Some(PathBuf::from("/elsewhere")),
        profile: Some(ProfileKind::Video),
        ..Choices::default()
    });
    assert_eq!(q.handle(Input::Dest(PathBuf::from("/elsewhere"))), [saved]);
    assert_eq!(q.handle(Input::Dest(PathBuf::from("/elsewhere"))), []);
    let saved = Effect::Save(Choices {
        dest: Some(PathBuf::from("/elsewhere")),
        profile: Some(ProfileKind::Analysis),
        ..Choices::default()
    });
    assert_eq!(
        q.handle(Input::DefaultProfile(ProfileKind::Analysis)),
        [saved]
    );
    let saved = Effect::Save(Choices {
        dest: Some(PathBuf::from("/elsewhere")),
        profile: Some(ProfileKind::Analysis),
        tutorial: Some(1),
        ..Choices::default()
    });
    assert_eq!(q.handle(Input::TutorialSeen(1)), [saved]);
    assert_eq!(q.handle(Input::TutorialSeen(1)), []);
    assert_eq!(q.handle(Input::TutorialSeen(0)), []);
}

#[test]
fn preferences_save_once_replan_held_jobs_and_start_queued_fetches() {
    let mut q = queue();
    q.handle(held("https://youtu.be/AAAAAAAAAAA"));
    let mut hd = resolved("Race");
    hd.info.formats.push(Format {
        id: "137".into(),
        video: Some(VideoStream {
            codec: VideoCodec::H264,
            height: Some(1080),
            fps: Some(30),
        }),
        audio: None,
        size: Some(25_000_000),
        bitrate: None,
        protocol: Protocol::Dash,
        drm: false,
    });
    let fx = q.handle(Input::Done(JobId(1), Outcome::Probed(Ok(hd))));
    assert_eq!(planned(&fx).as_deref(), Some("136+140"));

    let proxy = ProxyUrl::parse("http://127.0.0.1:8080").expect("proxy");
    let prefs = Preferences {
        clipboard: false,
        close_to_tray: true,
        height_cap: HeightCap::AtMost(1080),
        downloads: 3,
        proxy: ProxyMode::Manual(proxy.clone()),
        browser: BrowserChoice::Auto,
        updates: UpdatePrefs {
            auto_check: false,
            notify: false,
        },
        telemetry: false,
    };
    let fx = q.handle(Input::Preferences(prefs.clone()));
    assert_eq!(started(&fx), [], "replan does not re-probe");
    assert_eq!(planned(&fx).as_deref(), Some("137+140"));
    assert!(fx.contains(&Effect::Network(NetworkConfig {
        proxy: ProxyMode::Manual(proxy.clone()),
        browser: BrowserChoice::Auto,
    })));
    assert!(fx.contains(&Effect::Save(Choices {
        dest: Some(PathBuf::from("/videos")),
        profile: Some(ProfileKind::Video),
        tutorial: None,
        clipboard: Some(false),
        close_to_tray: Some(true),
        max_height: Some(HeightCap::AtMost(1080)),
        downloads: Some(3),
        proxy: Some(ProxyMode::Manual(proxy)),
        browser: Some(BrowserChoice::Auto),
        auto_update: Some(false),
        update_notifications: Some(false),
        telemetry: Some(false),
        last_version: None,
    })));
    assert_eq!(q.handle(Input::Preferences(prefs)), []);

    // Raising parallel downloads starts a queued ready fetch immediately.
    let mut q = queue();
    q.handle(paste(
        "https://youtu.be/AAAAAAAAAAA https://youtu.be/BBBBBBBBBBB https://youtu.be/CCCCCCCCCCC",
    ));
    q.handle(Input::Done(JobId(1), Outcome::Probed(Ok(resolved("A")))));
    q.handle(Input::Done(JobId(2), Outcome::Probed(Ok(resolved("B")))));
    q.handle(Input::Done(JobId(3), Outcome::Probed(Ok(resolved("C")))));
    assert_eq!(q.states()[2], (JobId(3), JobState::Ready));
    let fx = q.handle(Input::Preferences(Preferences {
        clipboard: true,
        close_to_tray: false,
        height_cap: HeightCap::Screen,
        downloads: 3,
        proxy: ProxyMode::System,
        browser: BrowserChoice::None,
        updates: UpdatePrefs::default(),
        telemetry: true,
    }));
    assert_eq!(started(&fx), [(JobId(3), Step::Fetch)]);
}

#[test]
fn pasting_a_failed_link_retries_in_place_and_section_fallback_trims_locally() {
    let mut q = queue();
    q.handle(paste("https://olympics.com/ru/video/some-race"));
    let geo = Failure::new(FailureKind::GeoBlocked, "geo restriction");
    q.handle(Input::Done(JobId(1), Outcome::Probed(Err(geo))));
    assert_eq!(
        q.states(),
        [(JobId(1), JobState::Failed(FailureKind::GeoBlocked))]
    );

    // Pasting the same failed link retries row 1 instead of duplicating it.
    let fx = q.handle(paste("https://olympics.com/ru/video/some-race"));
    assert_eq!(q.states(), [(JobId(1), JobState::Probing)]);
    assert_eq!(started(&fx), [(JobId(1), Step::Probe)]);

    // Section fetch that hits 403/proxy falls back to full download and local trim.
    let mut q = queue();
    let section = Section::new(
        std::time::Duration::from_secs(10),
        std::time::Duration::from_secs(30),
    )
    .expect("section");
    q.handle(held("https://youtu.be/AAAAAAAAAAA"));
    q.handle(Input::Done(JobId(1), Outcome::Probed(Ok(resolved("Race")))));
    let fx = q.handle(Input::Section(JobId(1), Some(section)));
    assert!(fx.iter().any(|e| matches!(
        e,
        Effect::Show(ViewUpdate::Planned { plan, .. }) if plan.section == Some(section)
    )));
    q.handle(Input::Start(JobId(1)));
    let fx = q.handle(Input::Done(
        JobId(1),
        Outcome::Fetched(Err(Failure::new(FailureKind::ProxyError, "socks"))),
    ));
    assert_eq!(started(&fx), [(JobId(1), Step::Probe)]);
    let fx = q.handle(Input::Done(JobId(1), Outcome::Probed(Ok(resolved("Race")))));
    let fetch = fx.iter().find_map(|e| match e {
        Effect::Start(_, Task::Fetch(t)) => Some(t.clone()),
        _ => None,
    });
    assert_eq!(fetch.expect("fallback fetch").plan.section, None);
    let fx = q.handle(Input::Done(
        JobId(1),
        Outcome::Fetched(Ok(PathBuf::from("/videos/.pastegrab-1/a.mp4"))),
    ));
    let convert = fx.iter().find_map(|e| match e {
        Effect::Start(_, Task::Convert(t)) => Some(t.clone()),
        _ => None,
    });
    assert_eq!(
        convert.expect("convert").trim,
        Some(Trim {
            start: std::time::Duration::from_secs(10),
            length: std::time::Duration::from_secs(20),
        })
    );
}
