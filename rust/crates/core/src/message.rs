//! Message bodies and printf formats.
use crate::ids;
use std::io;

/// `message_id` with `TMUX_ASK_MCP_ID`'s value as the candidate.
pub fn ask_token(candidate: Option<&str>) -> io::Result<String> {
    ids::message_id(candidate.unwrap_or(""))
}

/// The built-in printf formats.
pub const MESSAGES: &str = include_str!("messages.txt");

/// The printf formats ([`MESSAGES`]): one
/// `key=format` per line, with a literal `\n` standing for a newline.
pub struct Formats(Vec<(Vec<u8>, Vec<u8>)>);

impl Formats {
    pub fn parse(file: &[u8]) -> Formats {
        let mut rows: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        for line in file.split_inclusive(|&b| b == b'\n') {
            let mut line = line;
            while let [rest @ .., b'\n'] = line {
                line = rest;
            }
            let line = replace(line, b"\\n", b"\n");
            let Some(eq) = line.iter().position(|&b| b == b'=') else {
                continue;
            };
            let (key, format) = (line[..eq].to_vec(), line[eq + 1..].to_vec());
            rows.retain(|(k, _)| *k != key);
            rows.push((key, format));
        }
        Formats(rows)
    }

    fn get(&self, key: &[u8]) -> Result<&[u8], String> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_slice())
            .ok_or_else(|| {
                format!(
                    "message format '{}' is missing",
                    String::from_utf8_lossy(key)
                )
            })
    }
}

fn replace(text: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    out
}

/// Python's `bytes % tuple` for `%s` and `%%`, the only directives the
/// installed formats use.
fn printf(format: &[u8], args: &[&[u8]]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut next = args.iter();
    let mut i = 0;
    while i < format.len() {
        if format[i] != b'%' {
            out.push(format[i]);
            i += 1;
            continue;
        }
        match format.get(i + 1) {
            Some(b's') => out.extend_from_slice(
                next.next()
                    .ok_or("not enough arguments for format string")?,
            ),
            Some(b'%') => out.push(b'%'),
            _ => return Err("unsupported format character".into()),
        }
        i += 2;
    }
    if next.next().is_some() {
        return Err("not all arguments converted during bytes formatting".into());
    }
    Ok(out)
}

/// One message's parties and envelope options for [`message_body`].
pub struct Envelope<'a> {
    pub kind: &'a str,
    pub sender: &'a [u8],
    pub receiver: &'a [u8],
    /// An empty token draws a new one.
    pub token: &'a str,
    /// Extra reply flags, such as `--any`, shown in a request footer.
    pub flags: &'a [u8],
    /// `claude` selects the heredoc reply footer.
    pub adapter: &'a str,
}

/// `message_body`: the pasted envelope for a request, reply or notice.
/// Quiet notes have no paste body.
pub fn message_body(formats: &Formats, text: &[u8], e: &Envelope) -> Result<Vec<u8>, String> {
    let mut label = format!("{} from ", e.kind).into_bytes();
    label.extend_from_slice(e.sender);
    label.extend_from_slice(b" to ");
    label.extend_from_slice(e.receiver);
    let (sender, receiver) = (e.sender, e.receiver);
    let footer = match e.kind {
        "notice" | "reply" => formats.get(e.kind.as_bytes())?.to_vec(),
        "request" => {
            let mut extra = Vec::new();
            if !e.flags.is_empty() {
                extra.push(b' ');
                extra.extend_from_slice(e.flags);
            }
            if e.adapter == "claude" {
                printf(
                    formats.get(b"claude")?,
                    &[receiver, receiver, &extra, sender],
                )?
            } else {
                let args: [&[u8]; 5] = [receiver, receiver, &extra, sender, sender];
                printf(formats.get(b"request")?, &args)?
            }
        }
        _ => return Err("quiet notes have no paste body".into()),
    };
    let token = if e.token.is_empty() {
        ids::new_message_id().map_err(|e| e.to_string())?
    } else {
        e.token.to_string()
    };
    printf(
        formats.get(b"body")?,
        &[&label, token.as_bytes(), text, &footer, &label],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORMATS: &[u8] = MESSAGES.as_bytes();
    const TOKEN: &str = "m0123456789ab";

    fn envelope<'a>(
        kind: &'a str,
        token: &'a str,
        flags: &'a str,
        adapter: &'a str,
    ) -> Envelope<'a> {
        Envelope {
            kind,
            sender: b"a",
            receiver: b"b",
            token,
            flags: flags.as_bytes(),
            adapter,
        }
    }

    #[test]
    fn ask_token_keeps_valid_candidates() {
        assert_eq!(ask_token(Some(TOKEN)).unwrap(), TOKEN);
        let fresh = ask_token(Some("m0123")).unwrap();
        assert!(ids::valid_message_id(&fresh));
        assert!(ids::valid_message_id(&ask_token(None).unwrap()));
    }

    #[test]
    fn bodies_match_the_python_formats() {
        let f = Formats::parse(FORMATS);
        let body = |kind, flags, adapter| {
            let out = message_body(&f, b"hi\n", &envelope(kind, TOKEN, flags, adapter));
            String::from_utf8(out.unwrap()).unwrap()
        };
        assert_eq!(
            body("reply", "", ""),
            format!(
                "[reply from a to b via tmux-ask · {TOKEN}]\nhi\n\n\n(This is a reply. Do not answer it unless you have a new request.)\n[end of reply from a to b]"
            )
        );
        assert!(body("notice", "", "").contains("(This is a notice. No reply"));
        assert!(body("request", "--any", "claude").contains(
            "(You are b. When done, reply with:\ntmux-ask --from b --any --reply a <<'MSG'\n<your reply>\nMSG)"
        ));
        let generic = body("request", "", "codex");
        assert!(generic.contains("tmux-ask --from b --reply a \"answer\"."));
        assert!(generic.contains("use --reply a --summary"));
        assert_eq!(
            message_body(&f, b"x", &envelope("note", TOKEN, "", "")).unwrap_err(),
            "quiet notes have no paste body"
        );
        let fresh = message_body(&f, b"x", &envelope("reply", "", "", "")).unwrap();
        assert!(!String::from_utf8(fresh).unwrap().contains(TOKEN));
    }

    // Transcribed from tests/agents_core.py AskTests.
    #[test]
    fn message_templates() {
        let f = Formats::parse(FORMATS);
        let token = "m123456789abc";
        let text = b"100% $HOME\n\xff\n";
        let cases = [
            ("request", "claude", "", "You are b. When done, reply with:\ntmux-ask --from b --reply a <<'MSG'\n<your reply>\nMSG".to_string()),
            ("request", "codex", "--any ", "You are b. When done, send a reply as one quoted argument \
             (multi-line text is allowed): tmux-ask --from b --any  --reply a \"answer\". \
             For a long report, use --reply a --summary \"short summary\" -- \"full report\" \
             to retain the body and send only the summary plus a tmux-read pointer.".to_string()),
            ("notice", "", "", "This is a notice. No reply or action is needed; carry on with what you were doing.".to_string()),
            ("reply", "", "", "This is a reply. Do not answer it unless you have a new request.".to_string()),
        ];
        for (kind, adapter, flags, footer) in cases {
            let mut expected =
                format!("[{kind} from a to b via tmux-ask · {token}]\n").into_bytes();
            expected.extend_from_slice(text);
            expected.extend_from_slice(
                format!("\n\n({footer})\n[end of {kind} from a to b]").as_bytes(),
            );
            let out = message_body(&f, text, &envelope(kind, token, flags, adapter)).unwrap();
            assert_eq!(out, expected, "{kind} {adapter}");
        }
    }

    #[test]
    fn bodies_keep_percent_and_bytes_literal() {
        let f = Formats::parse(FORMATS);
        let mut e = envelope("reply", TOKEN, "", "");
        e.sender = b"a%s";
        let out = message_body(&f, b"100% \xff %s", &e).unwrap();
        assert!(out.windows(9).any(|w| w == b"100% \xff %s"));
        assert!(out.starts_with(b"[reply from a%s to b"));
    }

    #[test]
    fn printf_counts_arguments() {
        assert!(printf(b"%s %s", &[b"a"]).is_err());
        assert!(printf(b"%s", &[b"a", b"b"]).is_err());
        assert_eq!(printf(b"%%%s", &[b"a"]).unwrap(), b"%a");
    }
}
