use crate::cli::PresetCommand;

const URI_SCHEME_PREFIX: &str = "winsounddeck://";

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub fn percent_decode(input: &str) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(format!("Truncated percent-encoding in '{input}'"));
            }
            let hi = hex_nibble(bytes[i + 1])
                .ok_or_else(|| format!("Invalid percent-encoding escape in '{input}'"))?;
            let lo = hex_nibble(bytes[i + 2])
                .ok_or_else(|| format!("Invalid percent-encoding escape in '{input}'"))?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }

    String::from_utf8(out)
        .map_err(|_| format!("Percent-decoded URI segment is not valid UTF-8: '{input}'"))
}

fn strip_ascii_prefix_case_insensitive<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

pub fn parse_uri(raw: &str) -> Result<PresetCommand, String> {
    let mut trimmed = raw.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        trimmed = trimmed[1..trimmed.len() - 1].trim();
    }

    let rest = strip_ascii_prefix_case_insensitive(trimmed, URI_SCHEME_PREFIX)
        .ok_or_else(|| format!("Invalid URI '{raw}': expected scheme '{URI_SCHEME_PREFIX}'"))?;

    if rest.contains('?') || rest.contains('#') {
        return Err(format!(
            "Invalid URI '{raw}': query strings and fragments are not supported"
        ));
    }

    if let Some(encoded_target) = strip_ascii_prefix_case_insensitive(rest, "preset/apply/") {
        let encoded_target = encoded_target.strip_suffix('/').unwrap_or(encoded_target);
        if encoded_target.contains('/') {
            return Err(format!(
                "Invalid URI '{raw}': unexpected path segment in preset target"
            ));
        }
        let decoded = percent_decode(encoded_target)?;
        let target = decoded.trim();
        if target.is_empty() {
            return Err(format!(
                "Invalid URI '{raw}': preset target cannot be empty"
            ));
        }
        return Ok(PresetCommand::Apply {
            target: target.to_string(),
        });
    }

    let clear_candidate = rest.strip_suffix('/').unwrap_or(rest);
    if clear_candidate.eq_ignore_ascii_case("preset/clear") {
        return Ok(PresetCommand::Clear);
    }

    Err(format!(
        "Invalid URI '{raw}': expected 'winsounddeck://preset/apply/<target>' or 'winsounddeck://preset/clear'"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_decodes_ascii_spaces_and_utf8_emoji() {
        assert_eq!(percent_decode("audio-2"), Ok("audio-2".to_string()));
        assert_eq!(
            percent_decode("My%20Speakers"),
            Ok("My Speakers".to_string())
        );
        assert_eq!(
            percent_decode("%F0%9F%94%88%20Desk"),
            Ok("🔈 Desk".to_string())
        );
        assert_eq!(
            percent_decode("%F0%9F%8E%A7%20Desk"),
            Ok("🎧 Desk".to_string())
        );
        assert_eq!(
            percent_decode("%f0%9f%8e%a7%20Audio"),
            Ok("🎧 Audio".to_string())
        );
        assert_eq!(percent_decode("🎧%20Desk"), Ok("🎧 Desk".to_string()));
    }

    #[test]
    fn percent_decode_rejects_malformed_sequences_and_invalid_utf8() {
        assert!(percent_decode("abc%").is_err());
        assert!(percent_decode("abc%2").is_err());
        assert!(percent_decode("abc%ZZ").is_err());
        assert!(percent_decode("%FF%FE").is_err());
    }

    #[test]
    fn parse_uri_handles_apply_and_clear_variants() {
        assert_eq!(
            parse_uri("winsounddeck://preset/apply/audio-2"),
            Ok(PresetCommand::Apply {
                target: "audio-2".to_string(),
            })
        );
        assert_eq!(
            parse_uri("winsounddeck://preset/apply/My%20Speakers"),
            Ok(PresetCommand::Apply {
                target: "My Speakers".to_string(),
            })
        );
        assert_eq!(
            parse_uri("winsounddeck://preset/apply/%F0%9F%94%88%20Desk"),
            Ok(PresetCommand::Apply {
                target: "🔈 Desk".to_string(),
            })
        );
        assert_eq!(
            parse_uri("winsounddeck://preset/apply/%F0%9F%8E%A7%20Desk"),
            Ok(PresetCommand::Apply {
                target: "🎧 Desk".to_string(),
            })
        );
        assert_eq!(
            parse_uri("winsounddeck://preset/apply/🎧%20Desk"),
            Ok(PresetCommand::Apply {
                target: "🎧 Desk".to_string(),
            })
        );
        assert_eq!(
            parse_uri("  \"WinSoundDeck://Preset/Apply/speakers\"  "),
            Ok(PresetCommand::Apply {
                target: "speakers".to_string(),
            })
        );
        assert_eq!(
            parse_uri("winsounddeck://preset/apply/foo%2Fbar"),
            Ok(PresetCommand::Apply {
                target: "foo/bar".to_string(),
            })
        );
        assert_eq!(
            parse_uri("winsounddeck://preset/apply/speakers/"),
            Ok(PresetCommand::Apply {
                target: "speakers".to_string(),
            })
        );
        assert_eq!(
            parse_uri("winsounddeck://preset/apply/%F0%9F%8E%A7%20Desk/"),
            Ok(PresetCommand::Apply {
                target: "🎧 Desk".to_string(),
            })
        );
        assert_eq!(
            parse_uri("winsounddeck://preset/clear"),
            Ok(PresetCommand::Clear)
        );
        assert_eq!(
            parse_uri("WINSOUNDDECK://PRESET/CLEAR/"),
            Ok(PresetCommand::Clear)
        );
    }

    #[test]
    fn parse_uri_rejects_invalid_uris() {
        let invalid = [
            "",
            "   ",
            "http://preset/apply/speakers",
            "winsounddeck://",
            "winsounddeck://preset",
            "winsounddeck://preset/apply",
            "winsounddeck://preset/apply/",
            "winsounddeck://preset/apply//",
            "winsounddeck://preset/apply/%20%20",
            "winsounddeck://preset/apply/a/b",
            "winsounddeck://preset/apply/speakers//",
            "winsounddeck://preset/apply/speakers?foo=bar",
            "winsounddeck://preset/apply/speakers#frag",
            "winsounddeck://preset/clear?foo=bar",
            "winsounddeck://preset/clear#frag",
            "winsounddeck://preset/clear/extra",
            "winsounddeck://preset/list",
            "winsounddeck://other/apply/speakers",
            "winsounddeck://preset/apply/%ZZ",
            "winsounddeck://preset/apply/%FF",
        ];
        for raw in invalid {
            assert!(
                parse_uri(raw).is_err(),
                "expected error for URI {raw:?}, got Ok"
            );
        }
    }
}
