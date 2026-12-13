// SPDX-License-Identifier: MIT-0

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

/// True when the sidecar subtitle `sub_name` belongs to `media_name`: either the
/// exact same stem, or the media stem followed by one or more language / flag /
/// quality tags. So `Movie.en.srt`, `Movie.en.forced.srt` and `Show.1080p.srt`
/// all match their video, and `Show.S01E02.srt` does not.
pub fn subtitle_matches(sub_name: &str, media_name: &str) -> bool {
    if subtitle_mime(sub_name).is_none() {
        return false;
    }
    let Some((sub_stem, _)) = sub_name.rsplit_once('.') else {
        return false;
    };
    let sub = sub_stem.to_ascii_lowercase();
    let media = media_key(media_name);
    if sub == media {
        return true;
    }
    let Some(rest) = sub.strip_prefix(&format!("{media}.")) else {
        return false;
    };
    !rest.is_empty() && rest.split('.').all(is_tag_token)
}

/// A plausible language/flag/quality tag appended to a media stem.
fn is_tag_token(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 8
        && token.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Grouping key for a media file: filename without its extension.
pub fn media_key(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(stem, _)| stem)
        .unwrap_or(name)
        .to_ascii_lowercase()
}

/// A sidecar subtitle advertised alongside a video item.
#[derive(Clone, Debug)]
pub struct Subtitle {
    pub url: String,
    pub size: u64,
    pub mime: &'static str,
}

/// Uppercase type token used by Panasonic's `pv:subtitleFileType` attribute.
fn subtitle_file_type(mime: &str) -> &'static str {
    match mime {
        "text/vtt" => "VTT",
        "application/x-subrip" => "SUB",
        _ => "SRT",
    }
}

/// Lowercase type token used by Samsung's `sec:type` attribute.
fn subtitle_sec_type(mime: &str) -> &'static str {
    match mime {
        "text/vtt" => "vtt",
        "application/x-subrip" => "sub",
        _ => "srt",
    }
}

pub fn media_url(base_url: &str, rel: &str) -> String {
    let encoded = rel
        .split('/')
        .map(|segment| utf8_percent_encode(segment, URL_SEGMENT).to_string())
        .collect::<Vec<_>>()
        .join("/");
    format!("{base_url}/media/{encoded}")
}

/// Samsung's external-subtitle extension namespace.
pub const SEC_NS: &str = "http://www.sec.co.kr/dlna";
/// Panasonic's external-subtitle extension namespace.
pub const PV_NS: &str = "http://www.pv.com/pvns/";

pub fn didl_wrap(items: &str) -> String {
    format!(
        "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\" \
         xmlns:dlna=\"urn:schemas-dlna-org:metadata-1-0/\" \
         xmlns:sec=\"{SEC_NS}\" xmlns:pv=\"{PV_NS}\">{items}</DIDL-Lite>"
    )
}

pub fn item_xml(
    id: &str,
    parent_id: &str,
    title: &str,
    url: &str,
    size: u64,
    mime: &str,
    subtitles: &[Subtitle],
) -> String {
    // Panasonic: the first subtitle is advertised as attributes on the video
    // resource itself.
    let pv_attrs = subtitles.first().map_or_else(String::new, |s| {
        format!(
            " pv:subtitleFileUri=\"{}\" pv:subtitleFileType=\"{}\"",
            xml_escape(&s.url),
            subtitle_file_type(s.mime)
        )
    });

    // Extra <res> entries plus Samsung's <sec:CaptionInfo*> hints. Clients pick
    // whichever dialect they understand; the rest are ignored.
    let mut extra = String::new();
    for s in subtitles {
        extra.push_str(&format!(
            "<res protocolInfo=\"http-get:*:{}:*\" size=\"{}\">{}</res>",
            s.mime,
            s.size,
            xml_escape(&s.url)
        ));
    }
    for s in subtitles {
        let ty = subtitle_sec_type(s.mime);
        extra.push_str(&format!(
            "<sec:CaptionInfoEx sec:type=\"{ty}\">{}</sec:CaptionInfoEx>\
             <sec:CaptionInfo sec:type=\"{ty}\">{}</sec:CaptionInfo>",
            xml_escape(&s.url),
            xml_escape(&s.url)
        ));
    }

    format!(
        "<item id=\"{}\" parentID=\"{}\" restricted=\"1\">\
         <dc:title>{}</dc:title>\
         <upnp:class>{}</upnp:class>\
         <res protocolInfo=\"{}\" size=\"{}\"{pv_attrs}>{}</res>{extra}\
         </item>",
        xml_escape(id),
        xml_escape(parent_id),
        xml_escape(title),
        upnp_class(mime),
        xml_escape(&protocol_info(mime)),
        size,
        xml_escape(url),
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
        let video = "Show.S01E01.1080p.mkv";
        assert_eq!(media_key("Show.S01E01.1080p.mkv"), "show.s01e01.1080p");
        // plain, language-tagged and multi-tagged sidecars all attach
        assert!(subtitle_matches("Show.S01E01.1080p.srt", video));
        assert!(subtitle_matches("Show.S01E01.1080p.en.srt", video));
        assert!(subtitle_matches("Show.S01E01.1080p.eng.vtt", video));
        assert!(subtitle_matches("Show.S01E01.1080p.fr.sub", video));
        assert!(subtitle_matches("Show.S01E01.1080p.en.forced.srt", video));
        assert!(subtitle_matches("Show.S01E01.1080p.1080p.srt", video));
        // a different episode or an unrelated file must not match
        assert!(!subtitle_matches("Show.S01E02.srt", video));
        assert!(!subtitle_matches("Other.Movie.srt", video));
        // a video is not a subtitle
        assert!(!subtitle_matches("Show.S01E01.1080p.mkv", video));
        assert_eq!(subtitle_mime("x.srt"), Some("text/srt"));
        assert_eq!(subtitle_mime("x.mkv"), None);
    }

    #[test]
    fn subtitles_are_advertised_in_all_dialects() {
        let subs = vec![Subtitle {
            url: media_url("http://h:8200", "Movies/a b.en.srt"),
            size: 42,
            mime: "text/srt",
        }];
        let xml = item_xml(
            "f1",
            "0",
            "a b.mkv",
            &media_url("http://h:8200", "Movies/a b.mkv"),
            999,
            "video/x-matroska",
            &subs,
        );
        let srt = "http://h:8200/media/Movies/a%20b.en.srt";
        // generic additional resource
        assert!(xml.contains("protocolInfo=\"http-get:*:text/srt:*\""));
        assert!(xml.contains("size=\"42\""));
        // Panasonic attributes on the video resource
        assert!(xml.contains(&format!("pv:subtitleFileUri=\"{srt}\"")));
        assert!(xml.contains("pv:subtitleFileType=\"SRT\""));
        // Samsung caption hints
        assert!(xml.contains(&format!(
            "<sec:CaptionInfoEx sec:type=\"srt\">{srt}</sec:CaptionInfoEx>"
        )));
        assert!(xml.contains(&format!(
            "<sec:CaptionInfo sec:type=\"srt\">{srt}</sec:CaptionInfo>"
        )));
    }

    #[test]
    fn no_subtitles_means_no_caption_markup() {
        let xml = item_xml(
            "f1",
            "0",
            "a.mkv",
            "http://h:8200/media/a.mkv",
            1,
            "video/x-matroska",
            &[],
        );
        assert!(!xml.contains("pv:"));
        assert!(!xml.contains("sec:"));
        assert!(!xml.contains("text/srt"));
    }

    #[test]
    fn didl_root_declares_subtitle_namespaces() {
        let doc = didl_wrap("<item/>");
        assert!(doc.contains(&format!("xmlns:sec=\"{SEC_NS}\"")));
        assert!(doc.contains(&format!("xmlns:pv=\"{PV_NS}\"")));
    }
}
