use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

/// Convert a string with ANSI escape sequences into a vector of styled `Span`s
/// suitable for ratatui rendering.  Each contiguous run of characters sharing
/// the same style becomes one `Span`.
pub fn parse_ansi_to_spans(input: &str) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut current_text = String::new();
    let mut current_style = Style::default();
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch != '\x1b' && ch != '\u{9b}' {
            current_text.push(ch);
            continue;
        }
        if !current_text.is_empty() {
            spans.push(Span::styled(current_text.clone(), current_style));
            current_text.clear();
        }
        if ch == '\u{9b}' {
            parse_csi(
                &mut chars,
                &mut current_style,
                &mut spans,
                &mut current_text,
            );
            continue;
        }
        match chars.peek() {
            // OSC: ESC ] ... BEL or ST (ESC \). Dropped whole.
            Some(']') => {
                chars.next();
                let mut prev = '\0';
                for c in chars.by_ref() {
                    if c == '\x07' || (prev == '\x1b' && c == '\\') {
                        break;
                    }
                    prev = c;
                }
            }
            // CSI: ESC [ params intermediates final. Consumed whole; only a
            // final `m` changes style.
            Some('[') => {
                chars.next();
                parse_csi(
                    &mut chars,
                    &mut current_style,
                    &mut spans,
                    &mut current_text,
                );
            }
            // Any other escape: ESC plus the following byte, both dropped —
            // unless that byte is itself an ESC, which starts the next
            // sequence.
            Some('\x1b') => {}
            Some(_) => {
                chars.next();
            }
            None => {}
        }
    }
    if !current_text.is_empty() {
        spans.push(Span::styled(current_text, current_style));
    }
    spans
}

/// Consume one CSI sequence from `chars` (the introducer — `ESC [` or
/// `\u{9b}` — already consumed) and apply it. An unfinished sequence drops the
/// parameters and leaves the terminating ESC for the next loop iteration.
fn parse_csi(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    current_style: &mut Style,
    spans: &mut Vec<Span<'static>>,
    current_text: &mut String,
) {
    let mut seq = String::new();
    while let Some(&c) = chars.peek() {
        if !matches!(c, '\x20'..='\x3f') {
            break;
        }
        chars.next();
        seq.push(c);
    }
    // An ESC after the parameters means the sequence is unfinished: drop the
    // parameters and leave the ESC for the next loop iteration.
    if chars.peek() == Some(&'\x1b') {
        return;
    }
    match chars.next() {
        Some('m') => {
            *current_style = apply_sgr(*current_style, &seq);
        }
        Some(_) | None => {
            if !current_text.is_empty() {
                spans.push(Span::styled(current_text.clone(), *current_style));
                current_text.clear();
            }
        }
    }
}

/// Apply an SGR escape sequence to a `Style`. `seq` is the parameter bytes
/// between `ESC [` and the final `m` (possibly empty, meaning `0`).
fn apply_sgr(mut style: Style, seq: &str) -> Style {
    let params_str = if seq.is_empty() { "0" } else { seq };
    let parts: Vec<&str> = params_str.split(';').collect();
    let mut i = 0;
    while i < parts.len() {
        let part = parts[i];
        match part {
            "0" => style = Style::default(),
            "1" => style = style.add_modifier(Modifier::BOLD),
            "2" => style = style.add_modifier(Modifier::DIM),
            "3" => style = style.add_modifier(Modifier::ITALIC),
            "4" => style = style.add_modifier(Modifier::UNDERLINED),
            "7" => style = style.add_modifier(Modifier::REVERSED),
            "22" => style = style.remove_modifier(Modifier::BOLD | Modifier::DIM),
            "23" => style = style.remove_modifier(Modifier::ITALIC),
            "24" => style = style.remove_modifier(Modifier::UNDERLINED),
            "27" => style = style.remove_modifier(Modifier::REVERSED),
            "30" => style = style.fg(Color::Black),
            "31" => style = style.fg(Color::Red),
            "32" => style = style.fg(Color::Green),
            "33" => style = style.fg(Color::Yellow),
            "34" => style = style.fg(Color::Blue),
            "35" => style = style.fg(Color::Magenta),
            "36" => style = style.fg(Color::Cyan),
            "37" => style = style.fg(Color::Gray),
            "39" => style = style.fg(Color::Reset),
            "40" => style = style.bg(Color::Black),
            "41" => style = style.bg(Color::Red),
            "42" => style = style.bg(Color::Green),
            "43" => style = style.bg(Color::Yellow),
            "44" => style = style.bg(Color::Blue),
            "45" => style = style.bg(Color::Magenta),
            "46" => style = style.bg(Color::Cyan),
            "47" => style = style.bg(Color::Gray),
            "49" => style = style.bg(Color::Reset),
            "90" => style = style.fg(Color::DarkGray),
            "91" => style = style.fg(Color::LightRed),
            "92" => style = style.fg(Color::LightGreen),
            "93" => style = style.fg(Color::Yellow),
            "94" => style = style.fg(Color::Blue),
            "95" => style = style.fg(Color::Magenta),
            "96" => style = style.fg(Color::Cyan),
            "97" => style = style.fg(Color::Gray),
            "38" | "48" if i + 2 < parts.len() && parts[i + 1] == "5" => {
                if let Ok(idx) = parts[i + 2].parse::<u8>() {
                    let color = color_from_256(idx);
                    style = if part == "38" {
                        style.fg(color)
                    } else {
                        style.bg(color)
                    };
                    i += 2;
                }
            }
            "38" | "48" if i + 4 < parts.len() && parts[i + 1] == "2" => {
                if let (Ok(r), Ok(g), Ok(b)) = (
                    parts[i + 2].parse::<u8>(),
                    parts[i + 3].parse::<u8>(),
                    parts[i + 4].parse::<u8>(),
                ) {
                    let color = Color::Rgb(r, g, b);
                    style = if part == "38" {
                        style.fg(color)
                    } else {
                        style.bg(color)
                    };
                    i += 4;
                }
            }
            _ => {}
        }
        i += 1;
    }
    style
}

/// Map a 256-color index to a ratatui `Color`.
fn color_from_256(idx: u8) -> Color {
    match idx {
        0 => Color::Reset,
        1 => Color::Red,
        2 => Color::Green,
        3 => Color::Yellow,
        4 => Color::Blue,
        5 => Color::Magenta,
        6 => Color::Cyan,
        7 => Color::Gray,
        8 => Color::DarkGray,
        9 => Color::Red,
        10 => Color::Green,
        11 => Color::Yellow,
        12 => Color::Blue,
        13 => Color::Magenta,
        14 => Color::Cyan,
        15 => Color::White,
        _ => Color::Indexed(idx),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── #30 residue (M50 08)

    #[test]
    fn an_esc_inside_an_unfinished_csi_starts_a_new_sequence() {
        let spans = parse_ansi_to_spans("\x1b[1\x1b[31mred");
        assert_eq!(
            spans,
            vec![Span::styled("red", Style::default().fg(Color::Red))]
        );
    }

    #[test]
    fn esc_esc_drops_only_the_first() {
        let spans = parse_ansi_to_spans("\x1b\x1b[31mred");
        assert_eq!(
            spans,
            vec![Span::styled("red", Style::default().fg(Color::Red))]
        );
    }

    #[test]
    fn an_8bit_csi_is_parsed_as_esc_bracket() {
        assert_eq!(
            parse_ansi_to_spans("\u{9b}31mred"),
            vec![Span::styled("red", Style::default().fg(Color::Red))]
        );
        assert_eq!(parse_ansi_to_spans("\u{9b}5m"), vec![]);
    }

    #[test]
    fn an_8bit_sgr_after_text_keeps_the_text_unstyled() {
        let expected = vec![
            Span::raw("plain"),
            Span::styled("red", Style::default().fg(Color::Red)),
        ];
        assert_eq!(parse_ansi_to_spans("plain\u{9b}31mred"), expected);
        assert_eq!(parse_ansi_to_spans("plain\x1b[31mred"), expected);
    }

    #[test]
    fn an_8bit_csi_with_a_non_sgr_final_is_dropped_whole() {
        assert_eq!(
            parse_ansi_to_spans("a\u{9b}2Kb"),
            vec![Span::raw("a"), Span::raw("b")]
        );
    }
}
