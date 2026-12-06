//! What a source offers, as yt-dlp lists it, and what ffprobe finds in a fetched file.

/// Video codecs the planner tells apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VideoCodec {
    /// H.264, also called AVC.
    H264,
    /// H.265, also called HEVC.
    Hevc,
    /// VP8.
    Vp8,
    /// VP9.
    Vp9,
    /// AV1.
    Av1,
    /// MPEG-4 Part 2, common in old AVI files.
    Mpeg4,
    /// MPEG-2, as in broadcast and DVD archives.
    Mpeg2,
    /// Anything else.
    Other,
    /// A stream the source lists without naming its codec, as HLS variants without a CODECS
    /// attribute do; ffprobe names it after the fetch.
    Unknown,
}

fn lower_ascii<'a, const N: usize>(s: &str, buf: &'a mut [u8; N]) -> Option<&'a [u8]> {
    if !s.is_ascii() || s.len() > N {
        return None;
    }
    for (dst, &src) in buf.iter_mut().zip(s.as_bytes()) {
        *dst = src.to_ascii_lowercase();
    }
    Some(&buf[..s.len()])
}

impl VideoCodec {
    /// Reads an RFC 6381 string such as `avc1.640028` or an ffprobe name such as `h264`.
    /// `none` and an empty string mean there is no video stream.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        let base = name.split_once('.').map_or(name, |(base, _)| base);
        if base.is_empty() {
            return None;
        }
        let mut buf = [0_u8; 10];
        let codec = match lower_ascii(base, &mut buf) {
            Some(b"none") => return None,
            Some(b"avc1" | b"avc3" | b"h264") => Self::H264,
            Some(b"hev1" | b"hvc1" | b"hevc" | b"h265") => Self::Hevc,
            Some(b"vp8" | b"vp08") => Self::Vp8,
            Some(b"vp9" | b"vp09") => Self::Vp9,
            Some(b"av01" | b"av1") => Self::Av1,
            Some(b"mp4v" | b"mpeg4") => Self::Mpeg4,
            Some(b"mpeg2video" | b"mp2v") => Self::Mpeg2,
            _ => Self::Other,
        };
        Some(codec)
    }

    /// How cheap the codec is to decode on an old CPU; higher is cheaper. When a source has to
    /// be converted anyway, the cheaper one wins.
    #[must_use]
    pub const fn decode_ease(self) -> u32 {
        match self {
            Self::H264 | Self::Mpeg4 | Self::Mpeg2 | Self::Vp8 => 3,
            Self::Vp9 | Self::Hevc => 2,
            Self::Av1 => 1,
            Self::Other | Self::Unknown => 0,
        }
    }
}

/// Audio codecs the planner tells apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AudioCodec {
    /// AAC.
    Aac,
    /// MP3.
    Mp3,
    /// MPEG-1 Layer II, common in old broadcasts.
    Mp2,
    /// Opus.
    Opus,
    /// Vorbis.
    Vorbis,
    /// Dolby Digital.
    Ac3,
    /// Dolby Digital Plus.
    Eac3,
    /// FLAC.
    Flac,
    /// Anything else.
    Other,
    /// A stream the source lists without naming its codec; ffprobe names it after the fetch.
    Unknown,
}

impl AudioCodec {
    /// Reads an RFC 6381 string such as `mp4a.40.2` or an ffprobe name such as `aac`.
    /// `none` and an empty string mean there is no audio stream.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        // MP3 inside MP4 is signalled as an mp4a object type, not by its own name.
        if name.eq_ignore_ascii_case("mp4a.6b")
            || name.eq_ignore_ascii_case("mp4a.69")
            || name.eq_ignore_ascii_case("mp4a.40.34")
        {
            return Some(Self::Mp3);
        }
        let base = name.split_once('.').map_or(name, |(base, _)| base);
        if base.is_empty() {
            return None;
        }
        let mut buf = [0_u8; 6];
        let codec = match lower_ascii(base, &mut buf) {
            Some(b"none") => return None,
            Some(b"mp4a" | b"aac") => Self::Aac,
            Some(b"mp3") => Self::Mp3,
            Some(b"mp2") => Self::Mp2,
            Some(b"opus") => Self::Opus,
            Some(b"vorbis") => Self::Vorbis,
            Some(b"ac-3" | b"ac3") => Self::Ac3,
            Some(b"ec-3" | b"eac3") => Self::Eac3,
            Some(b"flac") => Self::Flac,
            _ => Self::Other,
        };
        Some(codec)
    }
}

/// How yt-dlp would fetch a format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Protocol {
    /// One HTTP(S) file.
    Http,
    /// HLS segments.
    Hls,
    /// DASH segments.
    Dash,
    /// Anything pastegrab does not fetch, such as storyboard images.
    Unsupported,
}

/// The video stream of a format or a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VideoStream {
    /// The codec.
    pub codec: VideoCodec,
    /// Height in pixels, when known.
    pub height: Option<u32>,
    /// Frames per second, rounded: 29.97 counts as 30.
    pub fps: Option<u16>,
}

/// The audio stream of a format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AudioStream {
    /// The codec.
    pub codec: AudioCodec,
    /// Kilobits per second, when known.
    pub bitrate: Option<u32>,
}

/// Words yt-dlp's `-f` reads as a choice of its own. A site could name a format `all` and turn
/// one download into every format the page has.
const SELECTOR_WORDS: [&str; 16] = [
    "all",
    "mergeall",
    "best",
    "worst",
    "b",
    "w",
    "bestvideo",
    "worstvideo",
    "bv",
    "wv",
    "bestaudio",
    "worstaudio",
    "ba",
    "wa",
    "bestvideo*",
    "bv*",
];

/// A format id that `-f` can only read as that format: letters, digits, `.`, `_`, `-` and `=`,
/// and none of yt-dlp's selector words. Extension words such as `mp4` stay allowed; as a
/// selector they mean the best format with that extension, which is what the planner picked.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FormatId(String);

impl FormatId {
    /// Whether `id` is safe to pass to `-f`.
    #[must_use]
    pub fn is_valid(id: &str) -> bool {
        let Some(&first) = id.as_bytes().first() else {
            return false;
        };
        let allowed = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'=');
        if !id.bytes().all(allowed) {
            return false;
        }
        // Every selector word starts with an ASCII letter; numeric ids skip the table.
        !first.is_ascii_alphabetic() || !SELECTOR_WORDS.iter().any(|w| w.eq_ignore_ascii_case(id))
    }

    /// The id, when it is safe to pass to `-f`.
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        Self::is_valid(id).then(|| Self(id.to_owned()))
    }

    /// The id as yt-dlp knows it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One entry in yt-dlp's format list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Format {
    /// yt-dlp's `format_id`, such as `137`.
    pub id: String,
    /// The video stream, if the format has one.
    pub video: Option<VideoStream>,
    /// The audio stream, if the format has one.
    pub audio: Option<AudioStream>,
    /// Bytes, exact or estimated by yt-dlp.
    pub size: Option<u64>,
    /// Total kilobits per second, used for estimates when the size is unknown.
    pub bitrate: Option<u32>,
    /// How yt-dlp would fetch it.
    pub protocol: Protocol,
    /// DRM-protected; pastegrab never touches these.
    pub drm: bool,
}

impl Format {
    /// A usable format is DRM-free, fetchable, carries video or sound, and has an id that
    /// `-f` reads as that format and nothing else.
    #[must_use]
    pub fn is_usable(&self) -> bool {
        !self.drm
            && self.protocol != Protocol::Unsupported
            && (self.video.is_some() || self.audio.is_some())
            && FormatId::is_valid(&self.id)
    }

    /// Bytes on the wire: the reported size, or the bitrate times the duration.
    #[must_use]
    pub fn estimated_bytes(&self, duration_secs: Option<u32>) -> Option<u64> {
        self.size.or_else(|| {
            let kbps = u64::from(self.bitrate?);
            kbps.checked_mul(125)?
                .checked_mul(u64::from(duration_secs?))
        })
    }
}

/// What yt-dlp reports about one video.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaInfo {
    /// The title as the site shows it.
    pub title: String,
    /// Length in seconds, when known.
    pub duration: Option<u32>,
    /// A live stream rather than a recording.
    pub is_live: bool,
    /// Every format the site offers.
    pub formats: Vec<Format>,
}

/// Container families as ffprobe reports them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    /// MP4, M4A and MOV.
    IsoBmff,
    /// MKV and `WebM`.
    Matroska,
    /// A bare MP3 stream.
    Mp3,
    /// FLV, MPEG-TS, AVI, MPEG-PS, Ogg and everything else.
    Other,
}

/// The video stream ffprobe found in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProbedVideo {
    /// Codec, height and frame rate.
    pub stream: VideoStream,
    /// ffprobe's `field_order` is `tt`, `bb`, `tb` or `bt`.
    pub interlaced: bool,
}

/// What ffprobe found in a fetched or local file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileProbe {
    /// The container family.
    pub family: Family,
    /// The first video stream, if any.
    pub video: Option<ProbedVideo>,
    /// The codec of the first audio stream, if any.
    pub audio: Option<AudioCodec>,
}

#[cfg(test)]
mod tests {
    use super::{AudioCodec, VideoCodec};

    #[test]
    fn video_codec_names() {
        assert_eq!(VideoCodec::parse("avc1.640028"), Some(VideoCodec::H264));
        assert_eq!(VideoCodec::parse("vp09.00.40.08"), Some(VideoCodec::Vp9));
        assert_eq!(VideoCodec::parse("av01.0.08M.08"), Some(VideoCodec::Av1));
        assert_eq!(VideoCodec::parse("mpeg2video"), Some(VideoCodec::Mpeg2));
        assert_eq!(VideoCodec::parse("none"), None);
        assert_eq!(VideoCodec::parse("theora"), Some(VideoCodec::Other));
    }

    #[test]
    fn audio_codec_names() {
        assert_eq!(AudioCodec::parse("mp4a.40.2"), Some(AudioCodec::Aac));
        assert_eq!(AudioCodec::parse("mp4a.6B"), Some(AudioCodec::Mp3));
        assert_eq!(AudioCodec::parse("opus"), Some(AudioCodec::Opus));
        assert_eq!(AudioCodec::parse("ec-3"), Some(AudioCodec::Eac3));
        assert_eq!(AudioCodec::parse("none"), None);
    }
}
