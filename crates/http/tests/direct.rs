//! The direct resolver and fetcher against a small HTTP server on localhost.

#![allow(clippy::expect_used, reason = "fixture helpers outside #[test] fns")]

mod common;

use std::sync::Mutex;

use pastegrab_app::Cancel;
use pastegrab_app::ports::{
    FetchRequest, Fetcher, Phase, ProbeRequest, Progress, ProgressSink, Resolved, Resolver, Source,
};
use pastegrab_domain::job::FailureKind;
use pastegrab_domain::link::{Link, analyze};
use pastegrab_domain::media::FormatId;
use pastegrab_domain::network::DownloadRoute;
use pastegrab_domain::plan::FetchPlan;
use pastegrab_http::Direct;
use pastegrab_testkit::TempDir;

use common::{serve, serve_counted};

fn mp4(len: usize) -> Vec<u8> {
    let mut body = b"\0\0\0\x18ftypmp42".to_vec();
    body.resize(len, 7);
    body
}

fn link(url: &str) -> Link {
    analyze(url).pop().expect("a link")
}

fn resolve(url: &str) -> Result<Resolved, pastegrab_app::Failure> {
    let link = link(url);
    let request = ProbeRequest {
        link: &link,
        work_dir: std::path::Path::new("/unused"),
        impersonate: false,
        route: &DownloadRoute::Direct,
    };
    Direct::default().resolve(request, &Cancel::default())
}

#[derive(Default)]
struct Last(Mutex<Option<Progress>>);

impl ProgressSink for Last {
    fn report(&self, phase: Phase, progress: Progress) {
        assert_eq!(phase, Phase::Download);
        *self.0.lock().expect("the last report") = Some(progress);
    }
}

fn fetch(
    url: &str,
    work: &std::path::Path,
) -> (Result<std::path::PathBuf, pastegrab_app::Failure>, Last) {
    fetch_with(&Direct::default(), url, work)
}

fn fetch_with(
    direct: &Direct,
    url: &str,
    work: &std::path::Path,
) -> (Result<std::path::PathBuf, pastegrab_app::Failure>, Last) {
    let plan = FetchPlan {
        format_ids: FormatId::parse("direct").into_iter().collect(),
        merge_into: None,
        section: None,
        expected_bytes: None,
        encodes_video: false,
    };
    let source = Source::Direct {
        url: url.to_owned(),
    };
    let last = Last::default();
    let request = FetchRequest {
        plan: &plan,
        source: &source,
        work_dir: work,
        route: &DownloadRoute::Direct,
    };
    let result = direct.fetch(request, &last, &Cancel::default());
    (result, last)
}

#[test]
fn a_direct_link_resolves_with_its_size_and_name() {
    let base = serve(mp4(300_000), 200, 1);
    let url = format!("{base}/media/%D0%B7%D0%B0%D0%B1%D0%B5%D0%B3.mp4");
    let found = resolve(&url).expect("a resolve");
    assert_eq!(found.info.title, "забег");
    assert_eq!(found.info.formats[0].size, Some(300_000));
    assert!(found.info.formats[0].video.is_some());
    assert_eq!(found.source, Source::Direct { url });
}

#[test]
fn a_fetch_streams_the_file_whole() {
    let body = mp4(700_000);
    let base = serve(body.clone(), 200, 1);
    let dir = TempDir::new("http-fetch").expect("a temp folder");
    let (file, last) = fetch(&format!("{base}/clip.mp4"), dir.path());
    let file = file.expect("a file");
    assert_eq!(file, dir.path().join("download.mp4"));
    assert_eq!(std::fs::read(&file).expect("the file"), body);
    let last = last.0.lock().expect("reports").expect("a report");
    assert_eq!((last.done, last.total), (700_000, Some(700_000)));
}

#[test]
fn a_page_that_is_no_media_never_lands() {
    let page = b"<!DOCTYPE html><html><body>nothing here</body></html>".repeat(10);
    let base = serve(page, 200, 2);
    let url = format!("{base}/video.mp4");
    let refused = resolve(&url).expect_err("not media");
    assert_eq!(refused.kind, FailureKind::Unsupported);
    let dir = TempDir::new("http-page").expect("a temp folder");
    let (file, _) = fetch(&url, dir.path());
    assert_eq!(file.expect_err("not media").kind, FailureKind::Unsupported);
    assert_eq!(
        std::fs::read_dir(dir.path()).expect("the folder").count(),
        0
    );
}

#[test]
fn a_missing_file_is_unavailable() {
    let base = serve(Vec::new(), 404, 1);
    let failure = resolve(&format!("{base}/gone.mp4")).expect_err("a 404");
    assert_eq!(failure.kind, FailureKind::Unavailable);
}

#[test]
fn a_large_file_comes_in_over_four_connections_whole() {
    let body = mp4(3_000_000);
    let (base, connections) = serve_counted(body.clone(), 200, 8, true);
    let dir = TempDir::new("http-split").expect("a temp folder");
    let direct = Direct::default().split_above(4, 1_000_000);
    let (file, last) = fetch_with(&direct, &format!("{base}/clip.mp4"), dir.path());
    assert_eq!(
        std::fs::read(file.expect("a file")).expect("the file"),
        body
    );
    assert_eq!(connections.load(std::sync::atomic::Ordering::SeqCst), 4);
    let last = last.0.lock().expect("reports").expect("a report");
    assert_eq!((last.done, last.total), (3_000_000, Some(3_000_000)));
}

#[test]
fn a_server_that_ignores_ranges_serves_the_file_over_one_connection() {
    let body = mp4(3_000_000);
    let (base, connections) = serve_counted(body.clone(), 200, 8, false);
    let dir = TempDir::new("http-whole").expect("a temp folder");
    let direct = Direct::default().split_above(4, 1_000_000);
    let (file, _) = fetch_with(&direct, &format!("{base}/clip.mp4"), dir.path());
    assert_eq!(
        std::fs::read(file.expect("a file")).expect("the file"),
        body
    );
    assert_eq!(connections.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn a_multi_chunk_split_steals_chunks_and_reassembles_every_byte_exact() {
    let mut body = b"\0\0\0\x18ftypmp42".to_vec();
    body.resize(12 * 1024 * 1024 + 137, 0);
    for (i, byte) in body.iter_mut().enumerate().skip(12) {
        *byte = u8::try_from((i * 31 + 7) & 0xFF).unwrap_or(0);
    }
    let (base, connections) = serve_counted(body.clone(), 200, 32, true);
    let dir = TempDir::new("http-steal").expect("a temp folder");
    let direct = Direct::default().split_above(4, 1_000_000);
    let (file, last) = fetch_with(&direct, &format!("{base}/clip.mp4"), dir.path());
    assert_eq!(
        std::fs::read(file.expect("a file")).expect("the file"),
        body
    );
    assert!(connections.load(std::sync::atomic::Ordering::SeqCst) >= 4);
    let last = last.0.lock().expect("reports").expect("a report");
    assert_eq!(
        (last.done, last.total),
        (body.len() as u64, Some(body.len() as u64))
    );
}

#[test]
fn a_browser_route_never_reaches_the_direct_client() {
    let route = DownloadRoute::Browser(None);
    assert!(!Resolver::supports_route(&Direct::default(), &route));
    assert!(!Fetcher::supports_route(&Direct::default(), &route));
    assert!(Resolver::supports_route(
        &Direct::default(),
        &DownloadRoute::Direct
    ));
}
