//! Parsers for ETHGlobal's redesigned showcase (2026+): compact listing
//! records in the flight stream and long-form fields on HTML detail pages.

use regex::Regex;
use serde_json::Value;

use crate::error::Result;
use crate::flight;
use crate::model::{Event, EventRef, Prize, Project};
use crate::parse;
use crate::redact;
use crate::scrape::slugify;

/// Extract compact project cards from a filtered listing page (`?events=…`).
pub fn extract_listing_records(html: &str) -> Vec<Value> {
    let stream = flight::extract_stream(html);
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let marker = "\"uuid\":\"";
    let mut start = 0usize;
    while let Some(rel) = stream[start..].find(marker) {
        let at = start + rel;
        let obj_start = stream[..at].rfind('{').unwrap_or(at);
        let slice = &stream[obj_start..];
        let Some(obj) = decode_json_object(slice) else {
            start = at + marker.len();
            continue;
        };
        let Some(id) = obj.get("uuid").and_then(Value::as_str) else {
            start = at + marker.len();
            continue;
        };
        if obj.get("slug").and_then(Value::as_str).is_none()
            || obj.get("eventSlug").and_then(Value::as_str).is_none()
        {
            start = at + marker.len();
            continue;
        }
        if seen.insert(id.to_string()) {
            out.push(obj);
        }
        start = at + marker.len();
    }
    out
}

fn decode_json_object(s: &str) -> Option<Value> {
    let dec = serde_json::Deserializer::from_str(s);
    dec.into_iter::<Value>().next()?.ok()
}

/// Build a partial [`Project`] from a listing card (detail fields filled later).
pub fn listing_card_to_project(card: &Value, now: &str) -> Option<Project> {
    let id = card.get("uuid")?.as_str()?.to_string();
    let slug = card.get("slug")?.as_str()?.to_string();
    let title = card.get("name")?.as_str()?.to_string();
    let event_slug = card.get("eventSlug")?.as_str()?.to_string();
    let event_name = card.get("eventName")?.as_str()?.to_string();
    let tagline = card
        .get("tagline")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let finalist = card
        .get("isFinalist")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let showcase_url = Project::showcase_url(&slug, &id);
    let banner_url = Some(format!(
        "https://cdn.ethglobal.com/projects/{id}/banner/default.jpg"
    ));
    let mut project = Project {
        id,
        slug,
        title,
        tagline,
        event: Some(EventRef {
            slug: event_slug,
            name: event_name,
            start_time: None,
        }),
        banner_url,
        logo_url: card
            .get("logoUrl")
            .and_then(Value::as_str)
            .filter(|u| u.starts_with("https://cdn.ethglobal.com/"))
            .map(str::to_string),
        video_url: None,
        youtube_id: None,
        screenshots: Vec::new(),
        demo_url: None,
        source_url: None,
        prizes: Vec::new(),
        finalist,
        description: None,
        how_its_made: None,
        auto_summary: None,
        scores: None,
        showcase_url,
        scraped_at: now.to_string(),
        detail_scraped: false,
    };
    redact::redact_project(&mut project);
    Some(project)
}

/// Slug + id from a saved detail page (canonical URL or og:url).
pub fn detail_ids_from_html(html: &str) -> Option<(String, String)> {
    let id = Regex::new(r"cdn\.ethglobal\.com/projects/([a-z0-9]{5})/")
        .ok()?
        .captures(html)?
        .get(1)?
        .as_str();
    let slug_re = Regex::new(&format!(r#"/showcase/([a-z0-9-]+)-{id}""#)).ok()?;
    let slug = slug_re.captures(html)?.get(1)?.as_str().to_string();
    Some((slug, id.to_string()))
}

/// Parse a project's long-form fields from its HTML detail page.
pub fn parse_detail_html(html: &str, slug: &str, id: &str, now: &str) -> Option<Project> {
    let mut base = listing_card_to_project(
        &serde_json::json!({
            "uuid": id,
            "slug": slug,
            "name": detail_title(html).unwrap_or_else(|| slug.to_string()),
            "eventSlug": "",
            "eventName": "",
            "tagline": detail_tagline(html),
            "isFinalist": false,
        }),
        now,
    )?;
    if let Some(t) = detail_title(html) {
        base.title = t;
    }
    base.tagline = detail_tagline(html);
    base.event = detail_event_ref(html);
    base.auto_summary = section_text(html, &["At a glance"]);
    base.description = section_text(html, &["Description"])
        .or_else(|| section_text(html, &["Project overview"]).map(|s| truncate_chars(&s, 500)));
    let overview = section_text(html, &["Project overview"]);
    if let Some(how) = section_text(
        html,
        &["How it's made", "How it&#x27;s made", "How it&apos;s made"],
    ) {
        base.how_its_made = Some(how);
    } else if let Some(ref ov) = overview {
        // Some pages only have overview (same as description length).
        if base.description.as_deref() != Some(ov.as_str()) {
            base.description = base.description.clone().or_else(|| Some(ov.clone()));
        }
    }
    if base.description.is_none() {
        base.description = overview;
    }

    let (demo_short, source_short) = detail_short_links(html);
    base.demo_url = demo_short;
    base.source_url = source_short;

    base.prizes = detail_prizes(html);
    base.finalist = base.finalist
        || base.prizes.iter().any(parse::prize_is_finalist)
        || plain_text(html).contains("Finalist");

    if let Some(v) = detail_mux_video(html) {
        base.video_url = Some(v);
    }
    base.screenshots = detail_screenshots(html, id);
    base.detail_scraped = true;
    base.scraped_at = now.to_string();
    redact::redact_project(&mut base);
    Some(base)
}

/// Parse event dates for one hackathon from `/events/<slug>`.
pub fn parse_event_page(html: &str, slug: &str) -> Option<Event> {
    let stream = flight::extract_stream(html);
    let needle = format!("\"slug\":\"{slug}\"");
    let idx = stream.find(&needle)?;
    let window = &stream[idx.saturating_sub(4000)..(idx + 4000).min(stream.len())];
    let name = extract_listing_records(html)
        .iter()
        .find_map(|c| {
            (c.get("eventSlug").and_then(Value::as_str) == Some(slug))
                .then(|| {
                    c.get("eventName")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .flatten()
        })
        .or_else(|| capture_event_display_name(window))?;
    let start = capture_one(&RX_START_TIME, window)?;
    let end = capture_one(&RX_END_TIME, window)?;
    let status = capture_one(&RX_STATUS, window).unwrap_or_else(|| "finished".into());
    Some(Event {
        id: capture_one(&RX_EVENT_ID, window).unwrap_or_else(|| slug.to_string()),
        name,
        slug: slug.to_string(),
        kind: Some("hackathon".into()),
        start_time: Some(start),
        end_time: Some(end),
        status: Some(status),
    })
}

fn capture_one(re: &Regex, s: &str) -> Option<String> {
    re.captures(s)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

fn capture_event_display_name(window: &str) -> Option<String> {
    let mut at = 0;
    while let Some(cap) = RX_EVENT_NAME.captures(&window[at..]) {
        let m = cap.get(1)?.as_str();
        let end = cap.get(0)?.end();
        if !m.starts_with("Next.")
            && !m.contains("Metadata")
            && m.len() > 3
            && !matches!(m, "viewport" | "Asia/Kolkata")
        {
            return Some(m.to_string());
        }
        at += end;
    }
    None
}

static RX_EVENT_NAME: std::sync::LazyLock<Regex> =
    std::sync::LazyLock::new(|| Regex::new(r#""name":"((?:\\.|[^"\\])+)""#).expect("rx"));
static RX_START_TIME: std::sync::LazyLock<Regex> =
    std::sync::LazyLock::new(|| Regex::new(r#""startTime":"([^"]+)""#).expect("rx"));
static RX_END_TIME: std::sync::LazyLock<Regex> =
    std::sync::LazyLock::new(|| Regex::new(r#""endTime":"([^"]+)""#).expect("rx"));
static RX_STATUS: std::sync::LazyLock<Regex> =
    std::sync::LazyLock::new(|| Regex::new(r#""status":"([^"]+)""#).expect("rx"));
static RX_EVENT_ID: std::sync::LazyLock<Regex> =
    std::sync::LazyLock::new(|| Regex::new(r#""id":"(\d+)""#).expect("rx"));

fn detail_title(html: &str) -> Option<String> {
    meta_content(html, "og:title").map(|s| s.trim_end_matches(" | ETHGlobal").to_string())
}

fn detail_tagline(html: &str) -> Option<String> {
    meta_content(html, "og:description").or_else(|| meta_content(html, "description"))
}

fn meta_content(html: &str, key: &str) -> Option<String> {
    let re = Regex::new(&format!(
        r#"<meta[^>]+(?:property|name)="{key}"[^>]+content="([^"]+)""#
    ))
    .ok()?;
    re.captures(html)
        .and_then(|c| c.get(1))
        .map(|m| html_entity_decode(m.as_str()))
}

fn detail_event_ref(html: &str) -> Option<EventRef> {
    let text = plain_text(html);
    let re = Regex::new(r"ETHGlobal [A-Za-z][A-Za-z0-9 ]{2,40}").ok()?;
    let name = re.find(&text)?.as_str().to_string();
    let slug = slugify(&name.replace("ETHGlobal ", ""));
    // Listing pages use slugs like `mumbai`, `tokyo2026` — prefer a card on the page.
    for card in extract_listing_records(html) {
        if card.get("uuid").is_some()
            && let (Some(es), Some(en)) = (
                card.get("eventSlug").and_then(Value::as_str),
                card.get("eventName").and_then(Value::as_str),
            )
        {
            return Some(EventRef {
                slug: es.to_string(),
                name: en.to_string(),
                start_time: None,
            });
        }
    }
    Some(EventRef {
        slug,
        name,
        start_time: None,
    })
}

fn section_text(html: &str, headings: &[&str]) -> Option<String> {
    for heading in headings {
        let patterns = [
            format!(r#"aria-label="{heading}""#),
            format!(r">{heading}</h2>"),
            format!(r">{heading}</h3>"),
            format!(r">{heading}</h4>"),
            format!(r">{heading}</p>"),
        ];
        for pat in &patterns {
            if let Some(idx) = html.find(pat)
                && let Some(text) = extract_following_paragraph(&html[idx..])
            {
                let t = collapse_ws(&html_entity_decode(&text));
                if !t.is_empty() {
                    return Some(t);
                }
            }
        }
    }
    None
}

fn extract_following_paragraph(fragment: &str) -> Option<String> {
    let re = Regex::new(r"(?is)<p[^>]*>(.*?)</p>").ok()?;
    for cap in re.captures_iter(fragment) {
        let raw = cap.get(1)?.as_str();
        let t = collapse_ws(&html_entity_decode(raw));
        if t.len() < 40 {
            continue;
        }
        if t.chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_whitespace() || c == '&')
        {
            continue;
        }
        return Some(raw.to_string());
    }
    None
}

fn detail_short_links(html: &str) -> (Option<String>, Option<String>) {
    let re = Regex::new(r#"(?is)<a[^>]+href="(https://[^"]+)"[^>]*>(.*?)</a>"#).expect("link rx");
    let mut demo = None;
    let mut source = None;
    let mut demo_short = None;
    let mut source_short = None;
    for cap in re.captures_iter(html) {
        let url = cap
            .get(1)
            .map(|m| m.as_str().to_string())
            .unwrap_or_default();
        if url.contains("ethglobal.com/showcase")
            || url.contains("cdn.ethglobal.com")
            || url.contains("image.mux.com")
        {
            continue;
        }
        let label = cap
            .get(2)
            .map(|m| collapse_ws(&html_entity_decode(m.as_str())))
            .unwrap_or_default();
        let label_l = label.to_lowercase();
        let short = url.contains("ethglob.al/") || url.contains("api.ethglobal.com/go/");
        if source.is_none()
            && (label_l.contains("github")
                || (label.contains('/') && !label.contains(' ') && !short))
        {
            if short {
                source_short = Some(url);
            } else if redact::is_http_url(&url) {
                source = Some(url);
            }
        } else if demo.is_none()
            && (label.contains('.')
                || label_l.contains("vercel")
                || label_l.contains(".app")
                || label_l.contains(".dev"))
        {
            if short {
                demo_short = Some(url);
            } else if redact::is_http_url(&url) {
                demo = Some(url);
            }
        }
    }
    (demo.or(demo_short), source.or(source_short))
}

fn detail_prizes(html: &str) -> Vec<Prize> {
    let text = plain_text(html);
    let mut out = Vec::new();
    let place_re = Regex::new(
        r"(?m)([A-Za-z0-9][A-Za-z0-9 '&]{0,48})\s+((?:\d(?:st|nd|rd) place|Finalist|Winner)(?:[^—\n]{0,80})?)\s*—\s*(.+)",
    )
    .expect("prize rx");
    for cap in place_re.captures_iter(&text) {
        let sponsor = cap.get(1).map(|m| m.as_str().trim().to_string());
        let placement = cap.get(2).map(|m| m.as_str().trim().to_string());
        let title = cap.get(3).map(|m| m.as_str().trim().to_string());
        if sponsor.as_deref() == Some("ETHGlobal") && placement.as_deref() == Some("Finalist") {
            continue;
        }
        out.push(Prize {
            sponsor,
            sponsor_id: None,
            placement,
            title: Some(title.unwrap_or_default()),
            amount: None,
        });
    }
    // Single-line finalist badges (e.g. "🏆 ETHGlobal Tokyo 2026 Finalist").
    let fin_re =
        Regex::new(r"(?m)(ETHGlobal[^—\n]{0,40})\s+(Finalist|[\u{1F3C6}] Finalist)").unwrap();
    for cap in fin_re.captures_iter(&text) {
        let sponsor = cap.get(1).map(|m| m.as_str().trim().to_string());
        let placement = Some("Finalist".into());
        if !out
            .iter()
            .any(|p| p.placement == placement && p.sponsor == sponsor)
        {
            out.push(Prize {
                sponsor,
                sponsor_id: None,
                placement,
                title: None,
                amount: None,
            });
        }
    }
    out
}

fn detail_mux_video(html: &str) -> Option<String> {
    let re = Regex::new(r"https://image\.mux\.com/([^/]+)/thumbnail\.png").ok()?;
    re.captures(html)
        .and_then(|c| c.get(1))
        .map(|m| format!("https://stream.mux.com/{}.m3u8", m.as_str()))
}

fn detail_screenshots(html: &str, id: &str) -> Vec<String> {
    let re = Regex::new(&format!(
        r#"https://cdn\.ethglobal\.com/projects/{id}/screenshots/[a-z0-9]+/default\.jpg"#
    ))
    .expect("shot rx");
    let mut out = Vec::new();
    for m in re.find_iter(html) {
        let u = m.as_str().to_string();
        if !out.contains(&u) {
            out.push(u);
        }
    }
    out
}

fn plain_text(html: &str) -> String {
    let no_script = Regex::new(r"(?is)<script.*?</script>|<style.*?</style>")
        .unwrap()
        .replace_all(html, " ");
    let no_tags = Regex::new(r"(?is)<[^>]+>")
        .unwrap()
        .replace_all(&no_script, " ");
    collapse_ws(&html_entity_decode(&no_tags))
}

fn collapse_ws(s: &str) -> String {
    Regex::new(r"\s+")
        .unwrap()
        .replace_all(s.trim(), " ")
        .into_owned()
}

fn html_entity_decode(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
}

fn truncate_chars(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let t: String = s.chars().take(n.saturating_sub(1)).collect();
        format!("{t}…")
    }
}

/// Listing + legacy flight parse: returns (projects, events).
pub fn parse_listing_page(html: &str, now: &str) -> Result<(Vec<Project>, Vec<Event>)> {
    if let Ok(doc) = flight::parse_html(html) {
        let legacy = parse::extract_projects(&doc, now);
        if !legacy.is_empty() {
            return Ok((legacy, parse::extract_events(&doc)));
        }
    }
    let cards = extract_listing_records(html);
    let projects: Vec<Project> = cards
        .iter()
        .filter_map(|c| listing_card_to_project(c, now))
        .collect();
    let events = flight::parse_html(html)
        .map(|doc| parse::extract_events(&doc))
        .unwrap_or_default();
    Ok((projects, events))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures")
                .join(name),
        )
        .unwrap()
    }

    #[test]
    fn listing_mumbai_page_yields_cards() {
        let html = fixture("listing-events-mumbai-page1.html");
        let cards = extract_listing_records(&html);
        assert!(
            cards.len() >= 25,
            "expected a page of cards, got {}",
            cards.len()
        );
        assert!(
            cards
                .iter()
                .all(|c| c.get("eventSlug").and_then(Value::as_str) == Some("mumbai"))
        );
    }

    #[test]
    fn detail_air_agents_prizes_and_summary() {
        let html = fixture("project-air-agents-eqoim.html");
        let p = parse_detail_html(&html, "air-agents", "eqoim", "2026-12-28T00:00:00Z").unwrap();
        assert!(
            p.auto_summary
                .as_ref()
                .is_some_and(|s| s.contains("AirPods"))
        );
        assert!(
            p.description
                .as_ref()
                .is_some_and(|s| s.contains("spatial"))
        );
        assert!(p.finalist);
        assert!(!p.prizes.is_empty());
    }

    #[test]
    fn event_mumbai_dates() {
        let html = fixture("event-mumbai.html");
        let stream = crate::flight::extract_stream(&html);
        assert!(
            stream.contains("\"slug\":\"mumbai\""),
            "stream missing mumbai slug (len {})",
            stream.len()
        );
        let e = parse_event_page(&html, "mumbai").unwrap();
        assert_eq!(e.slug, "mumbai");
        assert_eq!(e.start_time.as_deref(), Some("2026-11-05T00:00:00.000Z"));
        assert_eq!(e.end_time.as_deref(), Some("2026-11-07T00:00:00.000Z"));
    }
}
