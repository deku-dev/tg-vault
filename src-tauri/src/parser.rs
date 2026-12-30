use grammers_tl_types as tl;
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Default)]
pub struct ParsedMessage {
    pub caption_raw: String,
    pub prompt_raw: String,
    pub hashtags: Vec<String>,
    pub prompt_tags: Vec<String>,
    pub author: Option<String>,
    pub author_tag: Option<String>,
    pub aspect_ratio: Option<String>,
    pub bot_url: Option<String>,
}

static RE_HASHTAG: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)#([\p{L}\p{N}_]+)").unwrap());
static RE_RATIO: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)^(\d{1,2}x\d{1,2})$").unwrap());
static RE_SUBMISSION_TAG: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)^s\d{5,}$").unwrap());
static RE_AUTHOR_LINE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(?:🎨\s*)?(?:от|by|author:?)\s+([^\n(#]+?)(?:\s*\((#[\p{L}\p{N}_]+)\))?\s*$")
        .unwrap()
});
static RE_WEIGHT_SUFFIX: Lazy<Regex> =
    Lazy::new(|| Regex::new(r":\s*-?\d+(?:\.\d+)?\s*$").unwrap());
static RE_URL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"https?://[^\s<>]+").unwrap());

/// Safely slice a Rust UTF-8 string using Telegram UTF-16 code-unit offset and length.
pub fn slice_utf16(text: &str, offset: i32, length: i32) -> Option<String> {
    if offset < 0 || length <= 0 {
        return None;
    }
    let start_u16 = offset as usize;
    let end_u16 = start_u16.saturating_add(length as usize);

    let mut cur_u16 = 0usize;
    let mut byte_start: Option<usize> = None;
    let mut byte_end: Option<usize> = None;

    for (idx, ch) in text.char_indices() {
        if cur_u16 == start_u16 {
            byte_start = Some(idx);
        }
        cur_u16 += ch.len_utf16();
        if cur_u16 >= end_u16 {
            byte_end = Some(idx + ch.len_utf8());
            break;
        }
    }

    let s = byte_start?;
    let e = byte_end.unwrap_or(text.len());
    if s <= e && e <= text.len() {
        Some(text[s..e].to_string())
    } else {
        None
    }
}

pub fn parse_message_text(
    text: &str,
    entities: Option<&[tl::enums::MessageEntity]>,
    photo_dims: Option<(i32, i32)>,
) -> ParsedMessage {
    let mut hashtags_set = BTreeSet::new();
    let mut aspect_ratio: Option<String> = None;
    let mut author_tag: Option<String> = None;
    let mut blockquotes: Vec<String> = Vec::new();
    let mut code_blocks: Vec<String> = Vec::new();
    let mut bot_url: Option<String> = None;
    let mut fallback_url: Option<String> = None;

    if let Some(ents) = entities {
        for ent in ents {
            match ent {
                tl::enums::MessageEntity::Blockquote(b) => {
                    if let Some(s) = slice_utf16(text, b.offset, b.length) {
                        let trimmed = s.trim();
                        if !trimmed.is_empty() {
                            blockquotes.push(trimmed.to_string());
                        }
                    }
                }
                tl::enums::MessageEntity::Code(c) => {
                    if let Some(s) = slice_utf16(text, c.offset, c.length) {
                        let trimmed = s.trim();
                        if trimmed.len() >= 12 {
                            code_blocks.push(trimmed.to_string());
                        }
                    }
                }
                tl::enums::MessageEntity::Pre(p) => {
                    if let Some(s) = slice_utf16(text, p.offset, p.length) {
                        let trimmed = s.trim();
                        if !trimmed.is_empty() {
                            code_blocks.push(trimmed.to_string());
                        }
                    }
                }
                tl::enums::MessageEntity::TextUrl(u) => {
                    let label = slice_utf16(text, u.offset, u.length)
                        .unwrap_or_default()
                        .to_lowercase();
                    if label.contains("бот")
                        || label.contains("bot")
                        || label.contains("открыть")
                        || label.contains("open")
                    {
                        bot_url = Some(u.url.clone());
                    } else if fallback_url.is_none() && u.url.contains("t.me/") {
                        fallback_url = Some(u.url.clone());
                    }
                }
                tl::enums::MessageEntity::Hashtag(h) => {
                    if let Some(s) = slice_utf16(text, h.offset, h.length) {
                        let clean = s.trim_start_matches('#').trim().to_lowercase();
                        classify_hashtag(
                            &clean,
                            &mut hashtags_set,
                            &mut aspect_ratio,
                            &mut author_tag,
                        );
                    }
                }
                _ => {}
            }
        }
    }

    // Also scan text with regex in case entities were absent or partial
    for cap in RE_HASHTAG.captures_iter(text) {
        let clean = cap[1].to_lowercase();
        classify_hashtag(
            &clean,
            &mut hashtags_set,
            &mut aspect_ratio,
            &mut author_tag,
        );
    }

    // Parse author line: e.g. "🎨 От Shariy (#s422885414)"
    let mut author: Option<String> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(cap) = RE_AUTHOR_LINE.captures(trimmed) {
            let name = cap[1].trim();
            if !name.is_empty() && name.len() <= 64 {
                author = Some(name.to_string());
                if author_tag.is_none() {
                    if let Some(m) = cap.get(2) {
                        author_tag = Some(m.as_str().trim_start_matches('#').to_lowercase());
                    }
                }
                break;
            }
        }
    }

    if bot_url.is_none() {
        bot_url = fallback_url.or_else(|| RE_URL.find(text).map(|m| m.as_str().to_string()));
    }

    // Determine prompt text: prefer blockquote -> code block -> heuristic remaining lines
    let prompt_raw = if !blockquotes.is_empty() {
        blockquotes.join("\n")
    } else if !code_blocks.is_empty() {
        code_blocks.join("\n")
    } else {
        extract_fallback_prompt(text)
    };

    let prompt_tags = parse_prompt_tags(&prompt_raw);

    // Infer aspect ratio from photo dimensions if not in hashtags
    if aspect_ratio.is_none() {
        if let Some((w, h)) = photo_dims {
            aspect_ratio = infer_aspect_ratio(w, h);
        }
    }

    ParsedMessage {
        caption_raw: text.to_string(),
        prompt_raw,
        hashtags: hashtags_set.into_iter().collect(),
        prompt_tags,
        author,
        author_tag,
        aspect_ratio,
        bot_url,
    }
}

fn classify_hashtag(
    clean: &str,
    hashtags_set: &mut BTreeSet<String>,
    aspect_ratio: &mut Option<String>,
    author_tag: &mut Option<String>,
) {
    if clean.is_empty() {
        return;
    }
    if RE_SUBMISSION_TAG.is_match(clean) {
        if author_tag.is_none() {
            *author_tag = Some(clean.to_string());
        }
        return;
    }
    if RE_RATIO.is_match(clean) {
        if aspect_ratio.is_none() {
            *aspect_ratio = Some(clean.to_string());
        }
        hashtags_set.insert(clean.to_string());
        return;
    }
    hashtags_set.insert(clean.to_string());
}

fn extract_fallback_prompt(text: &str) -> String {
    let mut lines = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        // Skip pure hashtag lines
        if t.split_whitespace().all(|w| w.starts_with('#')) {
            continue;
        }
        // Skip author line and bot button line
        if RE_AUTHOR_LINE.is_match(t)
            || t.contains("Открыть в боте")
            || t.to_lowercase().contains("open in bot")
        {
            continue;
        }
        lines.push(t);
    }
    lines.join("\n")
}

/// Parse Stable Diffusion / Danbooru-style comma-separated prompt into clean searchable tags.
/// Handles weights like `(asaya minoru:0.4)`, nested parens like `(@iro (mywife sunny):0.3)`,
/// braces `{...}`, brackets `[...]`, and artist `@` prefixes.
pub fn parse_prompt_tags(prompt: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();

    for raw_part in prompt.split([',', '\n']) {
        let mut s = raw_part.trim();
        if s.is_empty() {
            continue;
        }

        // Strip balanced outer wrappers (), [], {} repeatedly, also stripping trailing weight `:0.5`
        loop {
            let before = s;
            s = s.trim();

            // Strip trailing weight if present before closing wrapper or at end
            if let Some(m) = RE_WEIGHT_SUFFIX.find(s) {
                s = s[..m.start()].trim();
            }

            if (s.starts_with('(') && s.ends_with(')'))
                || (s.starts_with('[') && s.ends_with(']'))
                || (s.starts_with('{') && s.ends_with('}'))
            {
                let inner = &s[1..s.len() - 1];
                // Only unwrap if inner parentheses remain balanced
                if parens_balanced(inner) {
                    s = inner.trim();
                }
            }

            if s == before {
                break;
            }
        }

        // Strip leading '@' artist prefix and any unbalanced outer wrappers
        let mut cleaned = s.trim_start_matches(['@', '+', '-', '*', ' ']).to_string();
        while cleaned.starts_with('(') && !parens_balanced(&cleaned) {
            cleaned.remove(0);
        }
        while cleaned.ends_with(')') && !parens_balanced(&cleaned) {
            cleaned.pop();
        }
        let cleaned = cleaned.trim_matches(['[', ']', '{', '}', ' ']);
        let cleaned = RE_WEIGHT_SUFFIX.replace(cleaned, "");
        let normalized: String = cleaned
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();

        if normalized.len() >= 2 && normalized.len() <= 80 && seen.insert(normalized.clone()) {
            out.push(normalized);
        }
    }

    out
}

fn parens_balanced(s: &str) -> bool {
    let mut depth = 0i32;
    for ch in s.chars() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn infer_aspect_ratio(w: i32, h: i32) -> Option<String> {
    if w <= 0 || h <= 0 {
        return None;
    }
    let ratio = w as f32 / h as f32;
    let candidates: &[(&str, f32)] = &[
        ("1x1", 1.0),
        ("2x3", 2.0 / 3.0),
        ("3x2", 3.0 / 2.0),
        ("3x4", 3.0 / 4.0),
        ("4x3", 4.0 / 3.0),
        ("9x16", 9.0 / 16.0),
        ("16x9", 16.0 / 9.0),
    ];
    candidates
        .iter()
        .min_by(|a, b| (a.1 - ratio).abs().total_cmp(&(b.1 - ratio).abs()))
        .filter(|(_, r)| (r - ratio).abs() < 0.14)
        .map(|(label, _)| (*label).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_screenshot_format_accurately() {
        let text = "#nekoxl #opus #16x9\n🎨 От Leaf (#s776661824)\n(@mino iii:0.5), (@iro (mywife sunny):0.3), (@cutesexyrobutts:0.4), 1girl\n↗️ Открыть в боте";
        let prompt_start_u16: i32 = text[..text.find("(@mino").unwrap()]
            .encode_utf16()
            .count() as i32;
        let prompt_str = "(@mino iii:0.5), (@iro (mywife sunny):0.3), (@cutesexyrobutts:0.4), 1girl";
        let prompt_len_u16: i32 = prompt_str.encode_utf16().count() as i32;

        let bot_start_u16: i32 = text[..text.find("Открыть").unwrap()]
            .encode_utf16()
            .count() as i32;
        let bot_len_u16: i32 = "Открыть в боте".encode_utf16().count() as i32;

        let entities = vec![
            tl::enums::MessageEntity::Blockquote(tl::types::MessageEntityBlockquote {
                collapsed: true,
                offset: prompt_start_u16,
                length: prompt_len_u16,
            }),
            tl::enums::MessageEntity::TextUrl(tl::types::MessageEntityTextUrl {
                offset: bot_start_u16,
                length: bot_len_u16,
                url: "https://t.me/stable_waifu_bot?start=123".to_string(),
            }),
        ];

        let parsed = parse_message_text(text, Some(&entities), Some((1280, 720)));
        assert_eq!(parsed.author.as_deref(), Some("Leaf"));
        assert_eq!(parsed.author_tag.as_deref(), Some("s776661824"));
        assert_eq!(parsed.aspect_ratio.as_deref(), Some("16x9"));
        assert!(parsed.hashtags.contains(&"nekoxl".to_string()));
        assert!(parsed.hashtags.contains(&"opus".to_string()));
        assert_eq!(
            parsed.bot_url.as_deref(),
            Some("https://t.me/stable_waifu_bot?start=123")
        );
        assert_eq!(parsed.prompt_raw, prompt_str);
        assert!(parsed.prompt_tags.contains(&"mino iii".to_string()));
        assert!(parsed.prompt_tags.contains(&"iro (mywife sunny)".to_string()));
        assert!(parsed.prompt_tags.contains(&"cutesexyrobutts".to_string()));
        assert!(parsed.prompt_tags.contains(&"1girl".to_string()));
    }
}
