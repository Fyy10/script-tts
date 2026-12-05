use anyhow::{Result, ensure};

/// A provider-independent unit of narration in script order.
pub struct SpeechSegment {
    pub title: String,
    pub text: String,
}

pub fn parse(markdown: &str) -> Result<Vec<SpeechSegment>> {
    let markdown = markdown.strip_prefix('\u{feff}').unwrap_or(markdown);
    let mut current = None::<SpeechSegment>;
    let mut segments = Vec::new();
    let mut paragraph_start = 0;

    for line in markdown.lines() {
        if let Some((level, title)) = atx_heading(line) {
            if level == 2 {
                finish(current.take(), &mut segments)?;
                ensure!(!title.is_empty(), "A level-two heading has no title");
                current = Some(SpeechSegment {
                    title: title.to_owned(),
                    text: String::new(),
                });
            }
            paragraph_start = current.as_ref().map_or(0, |segment| segment.text.len());
        } else if let Some(segment) = &mut current {
            if segment.text.len() > paragraph_start && is_setext_underline(line) {
                segment.text.truncate(paragraph_start);
                continue;
            }
            segment.text.push_str(line);
            segment.text.push('\n');
            if line.trim().is_empty() {
                paragraph_start = segment.text.len();
            }
        }
    }

    finish(current, &mut segments)?;
    ensure!(!segments.is_empty(), "The script contains no ## sections");
    Ok(segments)
}

fn atx_heading(line: &str) -> Option<(usize, &str)> {
    let line = heading_indent(line)?;
    let level = line.bytes().take_while(|&byte| byte == b'#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let title = &line[level..];
    if !title.is_empty() && !title.starts_with([' ', '\t']) {
        return None;
    }
    let title = title.trim_end_matches([' ', '\t']);
    let without_hashes = title.trim_end_matches('#');
    let title = if without_hashes.ends_with([' ', '\t']) {
        without_hashes
    } else {
        title
    };
    Some((level, title.trim()))
}

fn is_setext_underline(line: &str) -> bool {
    let Some(line) = heading_indent(line) else {
        return false;
    };
    let line = line.trim_end_matches([' ', '\t']);
    !line.is_empty()
        && (line.bytes().all(|byte| byte == b'=') || line.bytes().all(|byte| byte == b'-'))
}

fn heading_indent(line: &str) -> Option<&str> {
    let trimmed = line.trim_start_matches(' ');
    (line.len() - trimmed.len() <= 3).then_some(trimmed)
}

fn finish(segment: Option<SpeechSegment>, segments: &mut Vec<SpeechSegment>) -> Result<()> {
    if let Some(mut segment) = segment {
        let text = segment.text.trim();
        ensure!(
            !text.is_empty(),
            "Section {:?} has no narration text",
            segment.title
        );
        segment.text = text.to_owned();
        segments.push(segment);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_sections_and_preserves_plain_text() {
        let script = "\u{feff}# Video\r\nIntro\r\n  ## 开头 ##\r\n\r\nOne *literal* line.\r\n### Skip\r\nTwo lines.\r\n\r\nSkip this heading\r\n---\r\nLiteral #text.\r\n## End\r\nLast line.";
        let segments = parse(script).unwrap();

        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].title, "开头");
        assert_eq!(
            segments[0].text,
            "One *literal* line.\nTwo lines.\n\nLiteral #text."
        );
        assert_eq!(segments[1].title, "End");
        assert_eq!(segments[1].text, "Last line.");
    }

    #[test]
    fn rejects_missing_or_empty_sections() {
        for script in ["# Title\nText", "## Title\n### Skip", "## ###\nText"] {
            assert!(parse(script).is_err());
        }
    }
}
