// SPDX-License-Identifier: MIT-0

use std::collections::HashSet;
use std::io::SeekFrom;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::Router;
use percent_encoding::percent_decode_str;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

use crate::didl::{
    container_xml, didl_wrap, id_for_rel, item_xml, media_mime, media_url, rel_from_id,
    subtitle_matches, subtitle_mime, transfer_mode, Subtitle, CONTENT_FEATURES,
};
use crate::util::{extract_tag_text, make_uuid, server_string, xml_escape};
use crate::{Config, Shared};

pub fn router(state: Shared) -> Router {
    Router::new()
        .route("/", get(root_desc))
        .route("/rootDesc.xml", get(root_desc))
        .route("/ContentDirectory/scpd.xml", get(cd_scpd))
        .route("/ContentDirectory/control", any(cd_control))
        .route("/ContentDirectory/event", any(event))
        .route("/ConnectionManager/scpd.xml", get(cm_scpd))
        .route("/ConnectionManager/control", any(cm_control))
        .route("/ConnectionManager/event", any(event))
        .route("/media/{*path}", get(media))
        .fallback(not_found)
        .with_state(state)
}

// ---------------------------------------------------------------------------
// XML / SOAP responses
// ---------------------------------------------------------------------------

fn add_common_headers(mut res: Response) -> Response {
    let headers = res.headers_mut();
    if let Ok(value) = HeaderValue::from_str(&server_string()) {
        headers.insert("server", value);
    }
    if let Ok(value) = HeaderValue::from_str(&httpdate::fmt_http_date(SystemTime::now())) {
        headers.insert("date", value);
    }
    res
}

fn xml_response(body: String) -> Response {
    let res = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/xml; charset=\"utf-8\"")
        .header("ext", "")
        .body(Body::from(body))
        .unwrap();
    add_common_headers(res)
}

async fn not_found() -> Response {
    let res = (
        StatusCode::NOT_FOUND,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        "404 Not Found\n",
    )
        .into_response();
    add_common_headers(res)
}

fn empty_response(status: StatusCode) -> Response {
    add_common_headers(
        Response::builder()
            .status(status)
            .body(Body::empty())
            .unwrap(),
    )
}

fn device_description(cfg: &Config) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<root xmlns="urn:schemas-upnp-org:device-1-0" xmlns:dlna="urn:schemas-dlna-org:device-1-0">
  <specVersion><major>1</major><minor>0</minor></specVersion>
  <device>
    <deviceType>urn:schemas-upnp-org:device:MediaServer:1</deviceType>
    <friendlyName>{name}</friendlyName>
    <manufacturer>dlnaserv</manufacturer>
    <manufacturerURL>https://github.com/</manufacturerURL>
    <modelDescription>Simple directory-backed DLNA media server</modelDescription>
    <modelName>dlnaserv</modelName>
    <modelNumber>{version}</modelNumber>
    <serialNumber>{uuid}</serialNumber>
    <UDN>uuid:{uuid}</UDN>
    <dlna:X_DLNADOC>DMS-1.50</dlna:X_DLNADOC>
    <serviceList>
      <service>
        <serviceType>urn:schemas-upnp-org:service:ContentDirectory:1</serviceType>
        <serviceId>urn:upnp-org:serviceId:ContentDirectory</serviceId>
        <SCPDURL>/ContentDirectory/scpd.xml</SCPDURL>
        <controlURL>/ContentDirectory/control</controlURL>
        <eventSubURL>/ContentDirectory/event</eventSubURL>
      </service>
      <service>
        <serviceType>urn:schemas-upnp-org:service:ConnectionManager:1</serviceType>
        <serviceId>urn:upnp-org:serviceId:ConnectionManager</serviceId>
        <SCPDURL>/ConnectionManager/scpd.xml</SCPDURL>
        <controlURL>/ConnectionManager/control</controlURL>
        <eventSubURL>/ConnectionManager/event</eventSubURL>
      </service>
    </serviceList>
  </device>
</root>
"#,
        name = xml_escape(&cfg.name),
        version = env!("CARGO_PKG_VERSION"),
        uuid = cfg.uuid,
    )
}

async fn root_desc(State(state): State<Shared>) -> Response {
    xml_response(device_description(&state))
}

const CD_SCPD: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<scpd xmlns="urn:schemas-upnp-org:service-1-0">
  <specVersion><major>1</major><minor>0</minor></specVersion>
  <actionList>
    <action>
      <name>Browse</name>
      <argumentList>
        <argument><name>ObjectID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_ObjectID</relatedStateVariable></argument>
        <argument><name>BrowseFlag</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_BrowseFlag</relatedStateVariable></argument>
        <argument><name>Filter</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_Filter</relatedStateVariable></argument>
        <argument><name>StartingIndex</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_Index</relatedStateVariable></argument>
        <argument><name>RequestedCount</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_Count</relatedStateVariable></argument>
        <argument><name>SortCriteria</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_SortCriteria</relatedStateVariable></argument>
        <argument><name>Result</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_Result</relatedStateVariable></argument>
        <argument><name>NumberReturned</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_Count</relatedStateVariable></argument>
        <argument><name>TotalMatches</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_Count</relatedStateVariable></argument>
        <argument><name>UpdateID</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_UpdateID</relatedStateVariable></argument>
      </argumentList>
    </action>
    <action>
      <name>GetSearchCapabilities</name>
      <argumentList>
        <argument><name>SearchCaps</name><direction>out</direction><relatedStateVariable>SearchCapabilities</relatedStateVariable></argument>
      </argumentList>
    </action>
    <action>
      <name>GetSortCapabilities</name>
      <argumentList>
        <argument><name>SortCaps</name><direction>out</direction><relatedStateVariable>SortCapabilities</relatedStateVariable></argument>
      </argumentList>
    </action>
    <action>
      <name>GetSystemUpdateID</name>
      <argumentList>
        <argument><name>Id</name><direction>out</direction><relatedStateVariable>SystemUpdateID</relatedStateVariable></argument>
      </argumentList>
    </action>
  </actionList>
  <serviceStateTable>
    <stateVariable sendEvents="no"><name>A_ARG_TYPE_ObjectID</name><dataType>string</dataType></stateVariable>
    <stateVariable sendEvents="no"><name>A_ARG_TYPE_Result</name><dataType>string</dataType></stateVariable>
    <stateVariable sendEvents="no"><name>A_ARG_TYPE_BrowseFlag</name><dataType>string</dataType>
      <allowedValueList><allowedValue>BrowseMetadata</allowedValue><allowedValue>BrowseDirectChildren</allowedValue></allowedValueList>
    </stateVariable>
    <stateVariable sendEvents="no"><name>A_ARG_TYPE_Filter</name><dataType>string</dataType></stateVariable>
    <stateVariable sendEvents="no"><name>A_ARG_TYPE_SortCriteria</name><dataType>string</dataType></stateVariable>
    <stateVariable sendEvents="no"><name>A_ARG_TYPE_Index</name><dataType>ui4</dataType></stateVariable>
    <stateVariable sendEvents="no"><name>A_ARG_TYPE_Count</name><dataType>ui4</dataType></stateVariable>
    <stateVariable sendEvents="no"><name>A_ARG_TYPE_UpdateID</name><dataType>ui4</dataType></stateVariable>
    <stateVariable sendEvents="no"><name>SearchCapabilities</name><dataType>string</dataType></stateVariable>
    <stateVariable sendEvents="no"><name>SortCapabilities</name><dataType>string</dataType></stateVariable>
    <stateVariable sendEvents="yes"><name>SystemUpdateID</name><dataType>ui4</dataType></stateVariable>
  </serviceStateTable>
</scpd>
"#;

const CM_SCPD: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<scpd xmlns="urn:schemas-upnp-org:service-1-0">
  <specVersion><major>1</major><minor>0</minor></specVersion>
  <actionList>
    <action>
      <name>GetProtocolInfo</name>
      <argumentList>
        <argument><name>Source</name><direction>out</direction><relatedStateVariable>SourceProtocolInfo</relatedStateVariable></argument>
        <argument><name>Sink</name><direction>out</direction><relatedStateVariable>SinkProtocolInfo</relatedStateVariable></argument>
      </argumentList>
    </action>
    <action>
      <name>GetCurrentConnectionIDs</name>
      <argumentList>
        <argument><name>ConnectionIDs</name><direction>out</direction><relatedStateVariable>CurrentConnectionIDs</relatedStateVariable></argument>
      </argumentList>
    </action>
    <action>
      <name>GetCurrentConnectionInfo</name>
      <argumentList>
        <argument><name>ConnectionID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_ConnectionID</relatedStateVariable></argument>
        <argument><name>RcsID</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_RcsID</relatedStateVariable></argument>
        <argument><name>AVTransportID</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_AVTransportID</relatedStateVariable></argument>
        <argument><name>ProtocolInfo</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_ProtocolInfo</relatedStateVariable></argument>
        <argument><name>PeerConnectionManager</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_ConnectionManager</relatedStateVariable></argument>
        <argument><name>PeerConnectionID</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_ConnectionID</relatedStateVariable></argument>
        <argument><name>Direction</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_Direction</relatedStateVariable></argument>
        <argument><name>Status</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_ConnectionStatus</relatedStateVariable></argument>
      </argumentList>
    </action>
  </actionList>
  <serviceStateTable>
    <stateVariable sendEvents="yes"><name>SourceProtocolInfo</name><dataType>string</dataType></stateVariable>
    <stateVariable sendEvents="yes"><name>SinkProtocolInfo</name><dataType>string</dataType></stateVariable>
    <stateVariable sendEvents="yes"><name>CurrentConnectionIDs</name><dataType>string</dataType></stateVariable>
    <stateVariable sendEvents="no"><name>A_ARG_TYPE_ConnectionStatus</name><dataType>string</dataType>
      <allowedValueList><allowedValue>OK</allowedValue><allowedValue>ContentFormatMismatch</allowedValue><allowedValue>InsufficientBandwidth</allowedValue><allowedValue>UnreliableChannel</allowedValue><allowedValue>Unknown</allowedValue></allowedValueList>
    </stateVariable>
    <stateVariable sendEvents="no"><name>A_ARG_TYPE_ConnectionManager</name><dataType>string</dataType></stateVariable>
    <stateVariable sendEvents="no"><name>A_ARG_TYPE_Direction</name><dataType>string</dataType>
      <allowedValueList><allowedValue>Input</allowedValue><allowedValue>Output</allowedValue></allowedValueList>
    </stateVariable>
    <stateVariable sendEvents="no"><name>A_ARG_TYPE_ProtocolInfo</name><dataType>string</dataType></stateVariable>
    <stateVariable sendEvents="no"><name>A_ARG_TYPE_ConnectionID</name><dataType>i4</dataType></stateVariable>
    <stateVariable sendEvents="no"><name>A_ARG_TYPE_AVTransportID</name><dataType>i4</dataType></stateVariable>
    <stateVariable sendEvents="no"><name>A_ARG_TYPE_RcsID</name><dataType>i4</dataType></stateVariable>
  </serviceStateTable>
</scpd>
"#;

async fn cd_scpd() -> Response {
    xml_response(CD_SCPD.to_string())
}

async fn cm_scpd() -> Response {
    xml_response(CM_SCPD.to_string())
}

fn soap_envelope(service: &str, action: &str, inner: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/">
  <s:Body>
    <u:{action}Response xmlns:u="urn:schemas-upnp-org:service:{service}">
      {inner}
    </u:{action}Response>
  </s:Body>
</s:Envelope>
"#
    )
}

fn soap_fault(code: u16, description: &str) -> Response {
    let body = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/">
  <s:Body>
    <s:Fault>
      <faultcode>s:Client</faultcode>
      <faultstring>UPnPError</faultstring>
      <detail>
        <UPnPError xmlns="urn:schemas-upnp-org:control-1-0">
          <errorCode>{code}</errorCode>
          <errorDescription>{}</errorDescription>
        </UPnPError>
      </detail>
    </s:Fault>
  </s:Body>
</s:Envelope>
"#,
        xml_escape(description)
    );
    let res = Response::builder()
        .status(StatusCode::INTERNAL_SERVER_ERROR)
        .header(header::CONTENT_TYPE, "text/xml; charset=\"utf-8\"")
        .header("ext", "")
        .body(Body::from(body))
        .unwrap();
    add_common_headers(res)
}

fn action_from_request(headers: &axum::http::HeaderMap, body: &str) -> String {
    if let Some(value) = headers.get("soapaction").and_then(|v| v.to_str().ok()) {
        let value = value.trim().trim_matches('"');
        if let Some((_, action)) = value.rsplit_once('#') {
            if !action.is_empty() {
                return action.to_string();
            }
        }
        if !value.is_empty() {
            return value.to_string();
        }
    }
    for name in [
        "Browse",
        "GetSearchCapabilities",
        "GetSortCapabilities",
        "GetSystemUpdateID",
        "GetProtocolInfo",
        "GetCurrentConnectionIDs",
        "GetCurrentConnectionInfo",
    ] {
        if body.contains(name) {
            return name.to_string();
        }
    }
    String::new()
}

async fn read_body(req: Request) -> Option<String> {
    let bytes = axum::body::to_bytes(req.into_body(), 2 * 1024 * 1024)
        .await
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

// ---------------------------------------------------------------------------
// ContentDirectory
// ---------------------------------------------------------------------------

struct BrowseResult {
    didl: String,
    returned: u32,
    total: u32,
}

async fn cd_control(State(state): State<Shared>, req: Request) -> Response {
    let action = action_from_request(req.headers(), "");
    let Some(body) = read_body(req).await else {
        return soap_fault(402, "Invalid request body");
    };
    let action = if action.is_empty() {
        action_from_request(&axum::http::HeaderMap::new(), &body)
    } else {
        action
    };

    match action.as_str() {
        "Browse" => {
            let object_id = extract_tag_text(&body, "ObjectID").unwrap_or_else(|| "0".into());
            let browse_flag = extract_tag_text(&body, "BrowseFlag")
                .unwrap_or_else(|| "BrowseDirectChildren".into());
            let start = extract_tag_text(&body, "StartingIndex")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0);
            let count = extract_tag_text(&body, "RequestedCount")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0);

            match browse(&state, &object_id, &browse_flag, start, count).await {
                Ok(result) => {
                    let inner = format!(
                        "<Result>{}</Result><NumberReturned>{}</NumberReturned><TotalMatches>{}</TotalMatches><UpdateID>1</UpdateID>",
                        xml_escape(&result.didl),
                        result.returned,
                        result.total
                    );
                    xml_response(soap_envelope("ContentDirectory:1", "Browse", &inner))
                }
                Err(err) => soap_fault(701, &err),
            }
        }
        "GetSearchCapabilities" => xml_response(soap_envelope(
            "ContentDirectory:1",
            "GetSearchCapabilities",
            "<SearchCaps></SearchCaps>",
        )),
        "GetSortCapabilities" => xml_response(soap_envelope(
            "ContentDirectory:1",
            "GetSortCapabilities",
            "<SortCaps>dc:title</SortCaps>",
        )),
        "GetSystemUpdateID" => xml_response(soap_envelope(
            "ContentDirectory:1",
            "GetSystemUpdateID",
            "<Id>1</Id>",
        )),
        _ => soap_fault(401, "Invalid Action"),
    }
}

async fn resolve_path(root: &Path, rel: &str) -> std::io::Result<PathBuf> {
    if rel.is_empty() {
        return Ok(root.to_path_buf());
    }
    let mut path = root.to_path_buf();
    for component in Path::new(rel).components() {
        match component {
            Component::Normal(part) => path.push(part),
            Component::CurDir => {}
            _ => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "invalid path",
                ))
            }
        }
    }
    let canonical = tokio::fs::canonicalize(&path).await?;
    if canonical.starts_with(root) {
        Ok(canonical)
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "path escapes the shared directory",
        ))
    }
}

fn parent_id_for_rel(rel: &str) -> String {
    match rel.rsplit_once('/') {
        Some((parent, _)) if !parent.is_empty() => id_for_rel(parent, true),
        _ => "0".to_string(),
    }
}

/// Sidecar subtitles that sit next to one media file.
async fn subs_for_file(state: &Shared, rel: &str, file_name: &str) -> Vec<Subtitle> {
    let parent_rel = match rel.rsplit_once('/') {
        Some((parent, _)) => parent.to_string(),
        None => String::new(),
    };
    let Ok(parent_abs) = resolve_path(&state.root, &parent_rel).await else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let Ok(mut reader) = tokio::fs::read_dir(&parent_abs).await else {
        return out;
    };
    while let Ok(Some(entry)) = reader.next_entry().await {
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let Some(mime) = subtitle_mime(&name) else {
            continue;
        };
        if !subtitle_matches(&name, file_name) {
            continue;
        }
        let Ok(md) = tokio::fs::metadata(entry.path()).await else {
            continue;
        };
        let child_rel = if parent_rel.is_empty() {
            name.clone()
        } else {
            format!("{parent_rel}/{name}")
        };
        out.push(Subtitle {
            url: media_url(&state.base_url(), &child_rel),
            size: md.len(),
            mime,
        });
    }
    // SRT first: it is the most widely understood format, and Panasonic only
    // honours the single subtitle advertised on the video resource.
    out.sort_by(|a, b| {
        subtitle_rank(a.mime)
            .cmp(&subtitle_rank(b.mime))
            .then_with(|| a.url.cmp(&b.url))
    });
    out
}

/// Manifest title, with a "(+N subs)" hint when sidecar subtitles are attached
/// and the feature is enabled.
fn manifest_title(name: &str, subs: &[Subtitle], show_count: bool) -> String {
    if subs.is_empty() || !show_count {
        return name.to_string();
    }
    let n = subs.len();
    let noun = if n == 1 { "sub" } else { "subs" };
    format!("{name} (+{n} {noun})")
}

/// Preference order when several sidecar formats match one video.
fn subtitle_rank(mime: &str) -> u8 {
    match mime {
        "text/srt" => 0,
        "application/x-subrip" => 1,
        "text/vtt" => 2,
        _ => 3,
    }
}

async fn browse(
    state: &Shared,
    object_id: &str,
    browse_flag: &str,
    start: usize,
    count: usize,
) -> Result<BrowseResult, String> {
    let (rel, _) = rel_from_id(object_id).ok_or_else(|| "Invalid ObjectID".to_string())?;
    let abs = resolve_path(&state.root, &rel)
        .await
        .map_err(|_| "Object not found".to_string())?;
    let metadata = tokio::fs::metadata(&abs)
        .await
        .map_err(|_| "Object not found".to_string())?;
    let is_dir = metadata.is_dir();

    if browse_flag.eq_ignore_ascii_case("BrowseMetadata") {
        let id = id_for_rel(&rel, is_dir);
        let parent = if rel.is_empty() {
            "-1".to_string()
        } else {
            parent_id_for_rel(&rel)
        };
        let title = if rel.is_empty() {
            state.name.clone()
        } else {
            rel.rsplit('/').next().unwrap_or(&rel).to_string()
        };
        let xml = if is_dir {
            container_xml(&id, &parent, &title)
        } else {
            let url = media_url(&state.base_url(), &rel);
            let subs = subs_for_file(state, &rel, &title).await;
            let display = manifest_title(&title, &subs, state.subs_count);
            item_xml(
                &id,
                &parent,
                &display,
                &url,
                metadata.len(),
                media_mime(Path::new(&rel)),
                &subs,
            )
        };
        return Ok(BrowseResult {
            didl: didl_wrap(&xml),
            returned: 1,
            total: 1,
        });
    }

    if !is_dir {
        return Ok(BrowseResult {
            didl: didl_wrap(""),
            returned: 0,
            total: 0,
        });
    }

    let mut entries: Vec<(String, bool, u64, String)> = Vec::new();
    let mut reader = tokio::fs::read_dir(&abs)
        .await
        .map_err(|_| "Cannot read directory".to_string())?;
    while let Some(entry) = reader
        .next_entry()
        .await
        .map_err(|_| "Cannot read directory".to_string())?
    {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let child_rel = if rel.is_empty() {
            name.to_string()
        } else {
            format!("{rel}/{name}")
        };
        let Ok(md) = tokio::fs::metadata(entry.path()).await else {
            continue;
        };
        if !md.is_dir() && !md.is_file() {
            continue;
        }
        entries.push((name.to_string(), md.is_dir(), md.len(), child_rel));
    }

    // Never list aria2's own bookkeeping or stray .torrent files. In-progress
    // downloads ARE listed on purpose (the operator wants to see them even
    // though the not-yet-downloaded bytes are not playable).
    let mut ready: Vec<(String, bool, u64, String)> = Vec::with_capacity(entries.len());
    for entry in entries {
        let lower = entry.0.to_ascii_lowercase();
        if lower.ends_with(".aria2") || lower.ends_with(".torrent") {
            continue;
        }
        ready.push(entry);
    }
    let mut entries = ready;

    entries.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
            .then_with(|| a.0.cmp(&b.0))
    });

    // Sidecar subtitles are attached to their media item as extra resources and
    // caption hints. Collect them up front, then hide only the ones that were
    // actually attached, so a stray subtitle file never silently disappears.
    let sub_entries: Vec<(String, Subtitle)> = entries
        .iter()
        .filter(|(name, is_dir, _, _)| !*is_dir && subtitle_mime(name).is_some())
        .map(|(name, _, size, child_rel)| {
            let mime = subtitle_mime(name).expect("filtered above");
            (
                name.clone(),
                Subtitle {
                    url: media_url(&state.base_url(), child_rel),
                    size: *size,
                    mime,
                },
            )
        })
        .collect();

    let subs_for = |media_name: &str| -> Vec<Subtitle> {
        let mut out: Vec<Subtitle> = sub_entries
            .iter()
            .filter(|(sub_name, _)| subtitle_matches(sub_name, media_name))
            .map(|(_, sub)| sub.clone())
            .collect();
        out.sort_by(|a, b| {
            subtitle_rank(a.mime)
                .cmp(&subtitle_rank(b.mime))
                .then_with(|| a.url.cmp(&b.url))
        });
        out
    };

    let mut attached_subs: HashSet<String> = HashSet::new();
    for (name, is_dir, _, _) in &entries {
        if *is_dir || subtitle_mime(name).is_some() {
            continue;
        }
        for (sub_name, _) in &sub_entries {
            if subtitle_matches(sub_name, name) {
                attached_subs.insert(sub_name.clone());
            }
        }
    }
    entries.retain(|(name, is_dir, _, _)| *is_dir || !attached_subs.contains(name));

    let total = entries.len();
    let start = start.min(total);
    let end = if count == 0 {
        total
    } else {
        start.saturating_add(count).min(total)
    };

    let parent = id_for_rel(&rel, true);
    let mut items = String::new();
    for (name, is_dir, size, child_rel) in &entries[start..end] {
        let id = id_for_rel(child_rel, *is_dir);
        if *is_dir {
            items.push_str(&container_xml(&id, &parent, name));
        } else {
            let url = media_url(&state.base_url(), child_rel);
            // A subtitle file that was not attached anywhere is listed as a
            // plain item, without trying to attach subtitles to itself.
            let subs = if subtitle_mime(name).is_some() {
                Vec::new()
            } else {
                subs_for(name)
            };
            let display = manifest_title(name, &subs, state.subs_count);
            items.push_str(&item_xml(
                &id,
                &parent,
                &display,
                &url,
                *size,
                media_mime(Path::new(child_rel)),
                &subs,
            ));
        }
    }

    Ok(BrowseResult {
        didl: didl_wrap(&items),
        returned: (end - start) as u32,
        total: total as u32,
    })
}

// ---------------------------------------------------------------------------
// ConnectionManager
// ---------------------------------------------------------------------------

const PROTOCOL_MIMES: &[&str] = &[
    "video/mp4",
    "video/x-matroska",
    "video/x-msvideo",
    "video/mpeg",
    "video/mp2t",
    "video/quicktime",
    "video/webm",
    "video/x-ms-wmv",
    "audio/mpeg",
    "audio/flac",
    "audio/mp4",
    "audio/aac",
    "audio/ogg",
    "audio/wav",
    "image/jpeg",
    "image/png",
    "image/gif",
];

fn source_protocol_info() -> String {
    PROTOCOL_MIMES
        .iter()
        .map(|mime| format!("http-get:*:{mime}:{CONTENT_FEATURES}"))
        .collect::<Vec<_>>()
        .join(",")
}

async fn cm_control(State(_state): State<Shared>, req: Request) -> Response {
    let action = action_from_request(req.headers(), "");
    let Some(body) = read_body(req).await else {
        return soap_fault(402, "Invalid request body");
    };
    let action = if action.is_empty() {
        action_from_request(&axum::http::HeaderMap::new(), &body)
    } else {
        action
    };

    match action.as_str() {
        "GetProtocolInfo" => {
            let inner = format!(
                "<Source>{}</Source><Sink></Sink>",
                xml_escape(&source_protocol_info())
            );
            xml_response(soap_envelope(
                "ConnectionManager:1",
                "GetProtocolInfo",
                &inner,
            ))
        }
        "GetCurrentConnectionIDs" => xml_response(soap_envelope(
            "ConnectionManager:1",
            "GetCurrentConnectionIDs",
            "<ConnectionIDs>0</ConnectionIDs>",
        )),
        "GetCurrentConnectionInfo" => xml_response(soap_envelope(
            "ConnectionManager:1",
            "GetCurrentConnectionInfo",
            "<RcsID>0</RcsID><AVTransportID>0</AVTransportID><ProtocolInfo></ProtocolInfo>\
             <PeerConnectionManager></PeerConnectionManager><PeerConnectionID>-1</PeerConnectionID>\
             <Direction>Output</Direction><Status>OK</Status>",
        )),
        _ => soap_fault(401, "Invalid Action"),
    }
}

// ---------------------------------------------------------------------------
// Eventing (stubbed: clients may subscribe, we never send events)
// ---------------------------------------------------------------------------

static EVENT_COUNTER: AtomicU64 = AtomicU64::new(1);

async fn event(State(state): State<Shared>, req: Request) -> Response {
    let method = req.method();
    if method.as_str() == "SUBSCRIBE" {
        let n = EVENT_COUNTER.fetch_add(1, Ordering::Relaxed);
        let sid = format!("uuid:{}", make_uuid(&format!("{}-{n}", state.uuid)));
        let res = Response::builder()
            .status(StatusCode::OK)
            .header("sid", sid)
            .header("timeout", "Second-1800")
            .body(Body::empty())
            .unwrap();
        add_common_headers(res)
    } else if method.as_str() == "UNSUBSCRIBE" {
        empty_response(StatusCode::OK)
    } else {
        empty_response(StatusCode::METHOD_NOT_ALLOWED)
    }
}

// ---------------------------------------------------------------------------
// Media streaming with byte-range support
// ---------------------------------------------------------------------------

fn parse_range(header: &str, size: u64) -> Option<Result<(u64, u64), ()>> {
    let rest = header.trim().strip_prefix("bytes=")?;
    let first = rest.split(',').next()?.trim();
    let (start_s, end_s) = first.split_once('-')?;
    if size == 0 {
        return Some(Err(()));
    }
    if start_s.is_empty() {
        let suffix: u64 = end_s.parse().ok()?;
        if suffix == 0 {
            return Some(Err(()));
        }
        let start = size.saturating_sub(suffix);
        return Some(Ok((start, size - 1)));
    }
    let start: u64 = start_s.parse().ok()?;
    if start >= size {
        return Some(Err(()));
    }
    let end = if end_s.is_empty() {
        size - 1
    } else {
        end_s.parse::<u64>().ok()?.min(size - 1)
    };
    if end < start {
        return Some(Err(()));
    }
    Some(Ok((start, end)))
}

fn content_type_for(rel: &str) -> &'static str {
    media_mime(Path::new(rel))
}

async fn media(State(state): State<Shared>, req: Request) -> Response {
    let raw = req
        .uri()
        .path()
        .strip_prefix("/media/")
        .unwrap_or("")
        .to_string();
    let Ok(rel) = percent_decode_str(&raw).decode_utf8() else {
        return not_found().await;
    };
    let rel = rel.into_owned();
    let abs = match resolve_path(&state.root, &rel).await {
        Ok(path) => path,
        Err(_) => return not_found().await,
    };
    let metadata = match tokio::fs::metadata(&abs).await {
        Ok(md) if md.is_file() => md,
        _ => return not_found().await,
    };
    let size = metadata.len();
    let mime = content_type_for(&rel);

    // Samsung devices do not follow the DIDL caption hint directly: they issue a
    // HEAD (or GET) for the video and read the subtitle URL out of the response
    // headers. Emit it for the first sidecar subtitle, if any.
    let caption_url = if mime.starts_with("video/") {
        let file_name = rel.rsplit('/').next().unwrap_or(rel.as_str());
        subs_for_file(&state, &rel, file_name)
            .await
            .into_iter()
            .next()
            .map(|s| s.url)
    } else {
        None
    };

    let mut builder = Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header("transfermode.dlna.org", transfer_mode(mime))
        .header("contentfeatures.dlna.org", CONTENT_FEATURES);
    if let Some(url) = caption_url.as_deref() {
        builder = builder
            .header("CaptionInfo.sec", url)
            .header("getCaptionInfo.sec", url);
    }

    if req.method() == Method::HEAD {
        let res = builder
            .status(StatusCode::OK)
            .header(header::CONTENT_LENGTH, size)
            .body(Body::empty())
            .unwrap();
        return add_common_headers(res);
    }

    let range = req
        .headers()
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    let mut file = match tokio::fs::File::open(&abs).await {
        Ok(file) => file,
        Err(_) => return not_found().await,
    };

    if let Some(range_header) = range {
        match parse_range(&range_header, size) {
            Some(Ok((start, end))) => {
                let len = end - start + 1;
                if file.seek(SeekFrom::Start(start)).await.is_err() {
                    return not_found().await;
                }
                let stream = ReaderStream::new(file.take(len));
                let res = builder
                    .status(StatusCode::PARTIAL_CONTENT)
                    .header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"))
                    .header(header::CONTENT_LENGTH, len)
                    .body(Body::from_stream(stream))
                    .unwrap();
                return add_common_headers(res);
            }
            Some(Err(())) => {
                let res = Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(header::CONTENT_RANGE, format!("bytes */{size}"))
                    .header(header::CONTENT_LENGTH, 0)
                    .body(Body::empty())
                    .unwrap();
                return add_common_headers(res);
            }
            None => {}
        }
    }

    let stream = ReaderStream::new(file);
    let res = builder
        .status(StatusCode::OK)
        .header(header::CONTENT_LENGTH, size)
        .body(Body::from_stream(stream))
        .unwrap();
    add_common_headers(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ranges() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some(Ok((0, 99))));
        assert_eq!(parse_range("bytes=100-", 1000), Some(Ok((100, 999))));
        assert_eq!(parse_range("bytes=-100", 1000), Some(Ok((900, 999))));
        assert_eq!(parse_range("bytes=990-2000", 1000), Some(Ok((990, 999))));
        assert_eq!(parse_range("bytes=1000-", 1000), Some(Err(())));
        assert_eq!(parse_range("bytes=abc-def", 1000), None);
        assert_eq!(parse_range("items=0-1", 1000), None);
        assert_eq!(parse_range("bytes=0-0", 0), Some(Err(())));
    }

    #[test]
    fn parent_ids() {
        assert_eq!(parent_id_for_rel("a.mp4"), "0");
        assert_eq!(
            parent_id_for_rel("Movies/a.mp4"),
            id_for_rel("Movies", true)
        );
    }

    fn sub() -> Subtitle {
        Subtitle {
            url: "http://h/media/a.srt".to_string(),
            size: 1,
            mime: "text/srt",
        }
    }

    #[test]
    fn manifest_title_shows_sub_count() {
        assert_eq!(manifest_title("a.mkv", &[sub()], true), "a.mkv (+1 sub)");
        assert_eq!(
            manifest_title("a.mkv", &[sub(), sub(), sub()], true),
            "a.mkv (+3 subs)"
        );
        // disabled, or no subtitles: unchanged
        assert_eq!(manifest_title("a.mkv", &[sub()], false), "a.mkv");
        assert_eq!(manifest_title("a.mkv", &[], true), "a.mkv");
    }
}
