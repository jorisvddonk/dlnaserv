use std::path::Path;

use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};

use crate::util::{hex_decode, hex_encode, xml_escape};

/// Flags advertised for every object: byte-range seekable, no transcoding,
/// DLNA 1.5 streaming transfer mode.
pub const CONTENT_FEATURES: &str =
    "DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000";

/// Characters escaped in a single URL path segment. Everything outside this
/// set is percent-encoded, which keeps spaces and the like safe for players.
const URL_SEGMENT: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'<')
    .add(b'>')
    .add(b'`')
    .add(b'#')
    .add(b'?')
    .add(b'{')
    .add(b'}')
    .add(b'%')
    .add(b'/')
    .add(b'\\')
    .add(b'&')
    .add(b'+')
    .add(b'\'');

pub fn id_for_rel(rel: &str, is_dir: bool) -> String {
    if rel.is_empty() {
        return "0".to_string();
    }
    let prefix = if is_dir { 'd' } else { 'f' };
    format!("{prefix}{}", hex_encode(rel.as_bytes()))
}

pub fn rel_from_id(id: &str) -> Option<(String, bool)> {
    let id = id.trim();
    if id.is_empty() || id == "0" {
        return Some((String::new(), true));
    }
    let mut chars = id.chars();
    let is_dir = match chars.next()? {
        'd' => true,
        'f' => false,
        _ => return None,
    };
    let rel = String::from_utf8(hex_decode(chars.as_str())?).ok()?;
    if rel.is_empty() {
        return Some((String::new(), true));
    }
    if rel.starts_with('/')
        || rel
            .split('/')
            .any(|c| c.is_empty() || c == "." || c == "..")
    {
        return None;
    }
    Some((rel, is_dir))
}

pub fn media_mime(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "m4v" => "video/mp4",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "mov" => "video/quicktime",
        "wmv" => "video/x-ms-wmv",
        "mpg" | "mpeg" | "vob" => "video/mpeg",
        "ts" | "m2ts" | "mts" => "video/mp2t",
        "webm" => "video/webm",
        "flv" => "video/x-flv",
        "3gp" => "video/3gpp",
        "ogv" => "video/ogg",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "wma" => "audio/x-ms-wma",
        "flac" => "audio/flac",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "srt" => "text/srt",
        "vtt" => "text/vtt",
        "sub" => "application/x-subrip",
        "ass" | "ssa" => "text/x-ssa",
        _ => "application/octet-stream",
    }
}

pub fn upnp_class(mime: &str) -> &'static str {
    if mime.starts_with("video/") {
        "object.item.videoItem"
    } else if mime.starts_with("audio/") {
        "object.item.audioItem.musicTrack"
    } else if mime.starts_with("image/") {
        "object.item.imageItem.photo"
    } else {
        "object.item"
    }
}

pub fn transfer_mode(mime: &str) -> &'static str {
    if mime.starts_with("image/") {
        "Interactive"
    } else {
        "Streaming"
    }
}

pub fn protocol_info(mime: &str) -> String {
    format!("http-get:*:{mime}:{CONTENT_FEATURES}")
}

/// Subtitle sidecar extensions we advertise over DLNA.
pub fn subtitle_mime(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    match ext.as_str() {
        "srt" => Some("text/srt"),
        "vtt" => Some("text/vtt"),
        "sub" => Some("application/x-subrip"),
        _ => None,
    }
}

// language tags that may sit between a video's name and its extension
const LANG_TOKENS: &[&str] = &[
    "en", "eng", "english", "en-us", "eng-us", "en-gb", "eng-gb", "sdh", "hi", "forced",
];

/// Grouping key for a subtitle file: filename minus subtitle extension and minus
/// a trailing language tag. "Show.S01E01.en.srt" -> "show.s01e01".
pub fn subtitle_key(name: &str) -> Option<String> {
    subtitle_mime(name)?;
    let stem = name.rsplit_once('.')?.0;
    let mut key = stem.to_string();
    if let Some((base, tok)) = stem.rsplit_once('.') {
        if LANG_TOKENS.contains(&tok.to_ascii_lowercase().as_str()) {
            key = base.to_string();
        }
    }
    Some(key.to_ascii_lowercase())
}

/// Grouping key for a media file: filename without its extension.
pub fn media_key(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(stem, _)| stem)
        .unwrap_or(name)
        .to_ascii_lowercase()
}

/// `<res>` element for an external subtitle, as Kodi expects to find it.
pub fn subtitle_res(base_url: &str, rel: &str, size: u64, mime: &str) -> String {
    format!(
        "<res protocolInfo=\"http-get:*:{}:*\" size=\"{}\">{}</res>",
        mime,
        size,
        xml_escape(&media_url(base_url, rel))
    )
}

pub fn media_url(base_url: &str, rel: &str) -> String {
    let encoded = rel
        .split('/')
        .map(|segment| utf8_percent_encode(segment, URL_SEGMENT).to_string())
        .collect::<Vec<_>>()
        .join("/");
    format!("{base_url}/media/{encoded}")
}

pub fn didl_wrap(items: &str) -> String {
    format!(
        "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\" \
         xmlns:dlna=\"urn:schemas-dlna-org:metadata-1-0/\">{items}</DIDL-Lite>"
    )
}

pub fn item_xml(
    id: &str,
    parent_id: &str,
    title: &str,
    url: &str,
    size: u64,
    mime: &str,
    extra_res: &str,
) -> String {
    format!(
        "<item id=\"{}\" parentID=\"{}\" restricted=\"1\">\
         <dc:title>{}</dc:title>\
         <upnp:class>{}</upnp:class>\
         <res protocolInfo=\"{}\" size=\"{}\">{}</res>{}\
         </item>",
        xml_escape(id),
        xml_escape(parent_id),
        xml_escape(title),
        upnp_class(mime),
        xml_escape(&protocol_info(mime)),
        size,
        xml_escape(url),
        extra_res
    )
}

pub fn container_xml(id: &str, parent_id: &str, title: &str) -> String {
    format!(
        "<container id=\"{}\" parentID=\"{}\" restricted=\"1\" searchable=\"0\">\
         <dc:title>{}</dc:title>\
         <upnp:class>object.container.storageFolder</upnp:class>\
         </container>",
        xml_escape(id),
        xml_escape(parent_id),
        xml_escape(title)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_roundtrip() {
        assert_eq!(id_for_rel("", true), "0");
        let id = id_for_rel("Movies/My Film (2020).mp4", false);
        assert_eq!(
            rel_from_id(&id),
            Some(("Movies/My Film (2020).mp4".into(), false))
        );
        let dir = id_for_rel("Movies", true);
        assert_eq!(rel_from_id(&dir), Some(("Movies".into(), true)));
        assert_eq!(rel_from_id("bogus"), None);
        assert_eq!(rel_from_id("fzz"), None);
    }

    #[test]
    fn rejects_traversal_ids() {
        let id = format!("f{}", hex_encode(b"../secret.mp4"));
        assert_eq!(rel_from_id(&id), None);
    }

    #[test]
    fn maps_common_media_types() {
        assert_eq!(media_mime(Path::new("a.MP4")), "video/mp4");
        assert_eq!(media_mime(Path::new("a.mkv")), "video/x-matroska");
        assert_eq!(media_mime(Path::new("a.flac")), "audio/flac");
        assert_eq!(media_mime(Path::new("a.jpg")), "image/jpeg");
        assert_eq!(
            media_mime(Path::new("a.unknown")),
            "application/octet-stream"
        );
        assert_eq!(upnp_class("video/mp4"), "object.item.videoItem");
        assert_eq!(upnp_class("audio/mpeg"), "object.item.audioItem.musicTrack");
        assert_eq!(upnp_class("image/png"), "object.item.imageItem.photo");
        assert_eq!(upnp_class("application/octet-stream"), "object.item");
    }

    #[test]
    fn urls_are_percent_encoded() {
        let url = media_url("http://192.168.1.2:8200", "Movies/My Film & Fun.mp4");
        assert_eq!(
            url,
            "http://192.168.1.2:8200/media/Movies/My%20Film%20%26%20Fun.mp4"
        );
    }

    #[test]
    fn subtitle_sidecars_match_their_video() {
        // plain and language-tagged sidecars resolve to the video's key
        assert_eq!(media_key("Show.S01E01.1080p.mkv"), "show.s01e01.1080p");
        assert_eq!(
            subtitle_key("Show.S01E01.1080p.srt").as_deref(),
            Some("show.s01e01.1080p")
        );
        assert_eq!(
            subtitle_key("Show.S01E01.1080p.en.srt").as_deref(),
            Some("show.s01e01.1080p")
        );
        assert_eq!(
            subtitle_key("Show.S01E01.1080p.eng.vtt").as_deref(),
            Some("show.s01e01.1080p")
        );
        // a real extension is not a language tag
        assert_eq!(
            subtitle_key("Amelie.2001.FRENCH.srt").as_deref(),
            Some("amelie.2001.french")
        );
        assert_eq!(subtitle_mime("x.srt"), Some("text/srt"));
        assert_eq!(subtitle_mime("x.mkv"), None);
    }

    #[test]
    fn subtitle_res_is_advertised() {
        let res = subtitle_res("http://h:8200", "Movies/a b.en.srt", 42, "text/srt");
        assert!(res.contains("protocolInfo=\"http-get:*:text/srt:*\""));
        assert!(res.contains("size=\"42\""));
        assert!(res.contains("/media/Movies/a%20b.en.srt"));
    }
}
