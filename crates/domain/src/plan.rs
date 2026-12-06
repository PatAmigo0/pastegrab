//! The format planner, in two pure steps.
//!
//! Before the download, [`plan_fetch`] picks yt-dlp's formats so the file needs as little
//! conversion as possible. After it, [`plan_convert`] reads what ffprobe found in the real file and
//! decides per stream: copy, encode or drop. yt-dlp's list never says whether a video is
//! interlaced, and only the file itself does.

use std::cmp::Reverse;
use std::fmt;
use std::time::Duration;

use crate::media::{AudioCodec, AudioStream, FileProbe, Format, FormatId, MediaInfo, ProbedVideo};
use crate::media::{VideoCodec, VideoStream};
use crate::profile::{AudioGoal, Container, HeightCap, Profile, Rank, VideoGoal};

/// Facts about the PC that change the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Machine {
    /// Height of the primary screen in pixels.
    pub screen_height: u32,
}

/// A part of the source, such as one race out of a long replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Section {
    start: Duration,
    end: Duration,
}

impl Section {
    /// The part from `start` to `end`; `None` unless `end` comes after `start`.
    #[must_use]
    pub fn new(start: Duration, end: Duration) -> Option<Self> {
        (end > start).then_some(Self { start, end })
    }

    /// Where the part starts in the source.
    #[must_use]
    pub const fn start(self) -> Duration {
        self.start
    }

    /// Where the part ends in the source.
    #[must_use]
    pub const fn end(self) -> Duration {
        self.end
    }

    /// How long the part is.
    #[must_use]
    pub fn length(self) -> Duration {
        self.end.saturating_sub(self.start)
    }
}

/// Parses a human timecode (`SS`, `MM:SS` or `HH:MM:SS`) into a duration.
#[must_use]
pub fn parse_timecode(raw: &str) -> Option<Duration> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parse_u64 = |s: &str| {
        (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<u64>().ok())
            .flatten()
    };
    let mut parts = trimmed.split(':');
    let first = parts.next()?;
    let second = parts.next();
    let third = parts.next();
    if parts.next().is_some() {
        return None;
    }
    let secs = match (first, second, third) {
        (s, None, None) => parse_u64(s)?,
        (m, Some(s), None) => {
            let m = parse_u64(m)?;
            let s = parse_u64(s)?;
            if s >= 60 {
                return None;
            }
            m.checked_mul(60)?.checked_add(s)?
        }
        (h, Some(m), Some(s)) => {
            let h = parse_u64(h)?;
            let m = parse_u64(m)?;
            let s = parse_u64(s)?;
            if m >= 60 || s >= 60 {
                return None;
            }
            h.checked_mul(3600)?
                .checked_add(m.checked_mul(60)?)?
                .checked_add(s)?
        }
        (_, None, Some(_)) => return None,
    };
    Some(Duration::from_secs(secs))
}

/// Formats a duration as `M:SS` or `H:MM:SS`.
#[must_use]
pub fn format_timecode(at: Duration) -> String {
    let total = at.as_secs();
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// The exact cut the convert step makes, measured in the fetched file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Trim {
    /// Where the kept part starts.
    pub start: Duration,
    /// How long the kept part is.
    pub length: Duration,
}

/// What yt-dlp downloads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchPlan {
    /// Exact format ids; yt-dlp gets them joined with `+`.
    pub format_ids: Vec<FormatId>,
    /// The container yt-dlp merges a separate video and audio into.
    pub merge_into: Option<Container>,
    /// The part to download, when only part of the source is wanted.
    pub section: Option<Section>,
    /// Bytes expected on the wire, when every picked format reports a size or a bitrate.
    pub expected_bytes: Option<u64>,
    /// The video will need encoding, which takes minutes on an old PC; the UI warns about it.
    pub encodes_video: bool,
}

impl FetchPlan {
    /// The value for yt-dlp's `-f`, such as `137+140`.
    #[must_use]
    pub fn selector(&self) -> String {
        let ids: Vec<&str> = self.format_ids.iter().map(FormatId::as_str).collect();
        ids.join("+")
    }
}

/// Why no fetch plan exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlanError {
    /// Nothing is left after dropping DRM, storyboards and formats pastegrab cannot fetch.
    NoUsableFormat,
    /// The profile wants a video and the source has none.
    NoVideo,
    /// The profile wants sound and the source has none.
    NoAudio,
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoUsableFormat => "no usable format",
            Self::NoVideo => "the source has no video",
            Self::NoAudio => "the source has no sound",
        })
    }
}

impl std::error::Error for PlanError {}

/// What happens to the video stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VideoAction {
    /// Kept as it is.
    Copy,
    /// Encoded again.
    Encode(VideoEncode),
    /// Left out, or absent from the start.
    Drop,
}

/// How the video gets encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VideoEncode {
    /// The codec to encode into.
    pub codec: VideoCodec,
    /// Deinterlace at field rate: 25 interlaced frames a second become 50 progressive ones.
    pub deinterlace: bool,
    /// A keyframe at least every second, so scrubbing lands on exact frames.
    pub keyframe_every_second: bool,
}

/// What happens to the audio stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AudioAction {
    /// Kept as it is.
    Copy,
    /// Encoded into this codec.
    Encode(AudioCodec),
    /// Left out, or absent from the start.
    Drop,
}

/// The convert step, one ffmpeg run over the fetched file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Convert {
    /// The container of the finished file.
    pub container: Container,
    /// What happens to the video.
    pub video: VideoAction,
    /// What happens to the audio.
    pub audio: AudioAction,
    /// The exact cut, when a part was asked for.
    pub trim: Option<Trim>,
}

/// The standard heights a screen-sized cap picks from.
const LADDER: [u32; 6] = [360, 480, 720, 1080, 1440, 2160];

enum Picked<'a> {
    One([&'a Format; 1]),
    Two([&'a Format; 2]),
}

impl<'a> Picked<'a> {
    const fn as_slice(&self) -> &[&'a Format] {
        match self {
            Self::One(one) => one,
            Self::Two(two) => two,
        }
    }
}

/// Picks the formats yt-dlp downloads for `profile`.
///
/// Among videos under the height cap, a matching codec outranks height and frame rate, so a
/// conversion happens only when the site has no matching codec at all. The analysis profile
/// ranks frame rate first instead. Ties go to the codec that is cheaper to decode, then to the
/// smaller file.
///
/// # Errors
///
/// [`PlanError`] when the source has no usable format, or none with the video or sound the
/// profile needs.
pub fn plan_fetch(
    info: &MediaInfo,
    profile: &Profile,
    machine: Machine,
    section: Option<Section>,
) -> Result<FetchPlan, PlanError> {
    let formats = &info.formats;
    if !formats.iter().any(Format::is_usable) {
        return Err(PlanError::NoUsableFormat);
    }
    let duration = info.duration;
    let picked = match profile.video {
        Some(goal) => {
            let cap = height_cap(goal.cap, machine);
            let video =
                pick_video(formats, goal, cap, duration, false).ok_or(PlanError::NoVideo)?;
            if video.audio.is_some() {
                Picked::One([video])
            } else if let Some(audio) = pick_audio(formats, profile.audio, duration, false) {
                Picked::Two([video, audio])
            } else {
                // Without an audio-only format a muxed one keeps the sound; a silent source stays silent.
                let muxed = pick_video(formats, goal, cap, duration, true).unwrap_or(video);
                Picked::One([muxed])
            }
        }
        None => Picked::One([
            pick_audio(formats, profile.audio, duration, true).ok_or(PlanError::NoAudio)?
        ]),
    };
    let slice = picked.as_slice();
    let expected_bytes = slice
        .iter()
        .try_fold(0_u64, |sum, f| {
            sum.checked_add(f.estimated_bytes(duration)?)
        })
        .map(|bytes| share_of(bytes, duration, section));
    let mut format_ids = Vec::with_capacity(slice.len());
    for f in slice {
        if let Some(id) = FormatId::parse(&f.id) {
            format_ids.push(id);
        }
    }
    Ok(FetchPlan {
        format_ids,
        merge_into: merge_container(slice, profile.container),
        section,
        expected_bytes,
        encodes_video: profile.video.is_some()
            && (section.is_some() || video_mismatch(slice, profile)),
    })
}

/// Decides the convert step from what ffprobe found in the fetched file.
///
/// `None` means the file is already right and only needs its final name.
#[must_use]
pub fn plan_convert(probe: &FileProbe, profile: &Profile, trim: Option<Trim>) -> Option<Convert> {
    let container = profile.container;
    let video = match (profile.video, probe.video) {
        (Some(goal), Some(found)) => video_action(goal, found, container, trim.is_some()),
        _ => VideoAction::Drop,
    };
    let audio = probe.audio.map_or(AudioAction::Drop, |found| {
        audio_action(profile.audio, found, container)
    });
    let drops_a_stream = (video == VideoAction::Drop && probe.video.is_some())
        || (audio == AudioAction::Drop && probe.audio.is_some());
    let encodes =
        matches!(video, VideoAction::Encode(_)) || matches!(audio, AudioAction::Encode(_));
    let ready = probe.family == container.family() && !drops_a_stream && !encodes && trim.is_none();
    (!ready).then_some(Convert {
        container,
        video,
        audio,
        trim,
    })
}

fn height_cap(cap: HeightCap, machine: Machine) -> u32 {
    match cap {
        HeightCap::Screen => LADDER
            .iter()
            .copied()
            .rev()
            .find(|&height| height <= machine.screen_height)
            .unwrap_or(LADDER[0]),
        HeightCap::AtMost(height) => height,
        HeightCap::Unlimited => u32::MAX,
    }
}

fn pick_video(
    formats: &[Format],
    goal: VideoGoal,
    cap: u32,
    duration: Option<u32>,
    muxed_only: bool,
) -> Option<&Format> {
    let mut best_fit = None;
    let mut smallest_tall = None;
    for f in formats {
        if !f.is_usable() || (muxed_only && f.audio.is_none()) {
            continue;
        }
        let Some(v) = f.video else {
            continue;
        };
        match v.height {
            Some(height) if height > cap => {
                if smallest_tall.is_none_or(|(_, best)| height < best) {
                    smallest_tall = Some((f, height));
                }
            }
            _ => {
                let key = video_key(f, v, goal, duration);
                if best_fit.is_none_or(|(_, best)| key >= best) {
                    best_fit = Some((f, key));
                }
            }
        }
    }
    best_fit
        .map(|(f, _)| f)
        .or_else(|| smallest_tall.map(|(f, _)| f))
}

fn video_key(
    f: &Format,
    v: VideoStream,
    goal: VideoGoal,
    duration: Option<u32>,
) -> (u64, u64, u64, u64, u64, Reverse<u64>) {
    let codec = u64::from(goal.codec.is_none_or(|c| c == v.codec));
    let height = u64::from(v.height.unwrap_or(0));
    let bytes = f.estimated_bytes(duration);
    // Without a height, the bigger file is the better guess at quality.
    let unsized_quality = if v.height.is_none() {
        bytes.unwrap_or(0)
    } else {
        0
    };
    let fps = u64::from(v.fps.unwrap_or(0));
    let ease = u64::from(v.codec.decode_ease());
    let size = Reverse(bytes.unwrap_or(u64::MAX));
    match goal.rank {
        Rank::Height => (codec, height, unsized_quality, fps, ease, size),
        Rank::FrameRate => (fps, codec, height, unsized_quality, ease, size),
    }
}

/// The best audio-only format, or with `muxed_too`, the best format with sound of any kind.
fn pick_audio(
    formats: &[Format],
    goal: AudioGoal,
    duration: Option<u32>,
    muxed_too: bool,
) -> Option<&Format> {
    let mut best_only = None;
    let mut best_muxed = None;
    for f in formats {
        if !f.is_usable() {
            continue;
        }
        let Some(a) = f.audio else {
            continue;
        };
        if f.video.is_none() {
            let key = audio_key(f, a, goal, duration);
            if best_only.is_none_or(|(_, best)| key >= best) {
                best_only = Some((f, key));
            }
        } else if muxed_too && best_only.is_none() {
            let key = audio_key(f, a, goal, duration);
            if best_muxed.is_none_or(|(_, best)| key >= best) {
                best_muxed = Some((f, key));
            }
        }
    }
    best_only
        .map(|(f, _)| f)
        .or_else(|| best_muxed.map(|(f, _)| f))
}

fn audio_key(
    f: &Format,
    a: AudioStream,
    goal: AudioGoal,
    duration: Option<u32>,
) -> (u32, u32, Reverse<u64>) {
    let codec = u32::from(goal.codec.is_none_or(|c| c == a.codec));
    let bitrate = a.bitrate.unwrap_or(0);
    let size = Reverse(f.estimated_bytes(duration).unwrap_or(u64::MAX));
    (codec, bitrate, size)
}

/// yt-dlp merges into the profile's container when it takes both codecs, and into MKV otherwise.
fn merge_container(picked: &[&Format], target: Container) -> Option<Container> {
    let [video, audio] = picked else {
        return None;
    };
    let fits = video.video.is_some_and(|v| target.accepts_video(v.codec))
        && audio.audio.is_some_and(|a| target.accepts_audio(a.codec));
    Some(if fits { target } else { Container::Mkv })
}

fn video_mismatch(picked: &[&Format], profile: &Profile) -> bool {
    let Some(wanted) = profile.video.and_then(|goal| goal.codec) else {
        return false;
    };
    picked
        .iter()
        .filter_map(|f| f.video)
        .any(|v| v.codec != wanted)
}

/// The share of `bytes` a section takes, assuming an even bitrate.
fn share_of(bytes: u64, duration: Option<u32>, section: Option<Section>) -> u64 {
    match (duration, section) {
        (Some(total), Some(section)) if total > 0 => {
            let part = section.length().as_secs().min(u64::from(total));
            let share = u128::from(bytes) * u128::from(part) / u128::from(total);
            u64::try_from(share).unwrap_or(u64::MAX)
        }
        _ => bytes,
    }
}

fn video_action(
    goal: VideoGoal,
    found: ProbedVideo,
    container: Container,
    cutting: bool,
) -> VideoAction {
    let source = found.stream.codec;
    let keeps_codec = goal.codec.is_none_or(|c| c == source) && container.accepts_video(source);
    let must_encode = !keeps_codec || cutting || (found.interlaced && goal.analysis);
    if !must_encode {
        return VideoAction::Copy;
    }
    // Any other target would mean libvpx or libaom encoding on an old CPU.
    let codec = goal
        .codec
        .filter(|&c| container.accepts_video(c))
        .unwrap_or(VideoCodec::H264);
    VideoAction::Encode(VideoEncode {
        codec,
        deinterlace: found.interlaced,
        keyframe_every_second: goal.analysis,
    })
}

fn audio_action(goal: AudioGoal, found: AudioCodec, container: Container) -> AudioAction {
    if goal.codec.is_none_or(|c| c == found) && container.accepts_audio(found) {
        return AudioAction::Copy;
    }
    let codec = goal
        .codec
        .filter(|&c| container.accepts_audio(c))
        .unwrap_or(AudioCodec::Aac);
    AudioAction::Encode(codec)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{format_timecode, parse_timecode};

    #[test]
    fn timecodes_parse_and_format() {
        assert_eq!(parse_timecode("45"), Some(Duration::from_secs(45)));
        assert_eq!(parse_timecode("1:05"), Some(Duration::from_secs(65)));
        assert_eq!(parse_timecode("1:23:10"), Some(Duration::from_secs(4990)));
        assert_eq!(parse_timecode(" 0:00 "), Some(Duration::ZERO));
        assert_eq!(parse_timecode(""), None);
        assert_eq!(parse_timecode("1:60"), None);
        assert_eq!(parse_timecode("1:60:00"), None);
        assert_eq!(parse_timecode("-5"), None);
        assert_eq!(parse_timecode("1:2:3:4"), None);
        assert_eq!(format_timecode(Duration::from_secs(65)), "1:05");
        assert_eq!(format_timecode(Duration::from_secs(4990)), "1:23:10");
    }
}
