//! Message bodies and the `tmux-ask` argument parser
//! (`bin/tmux_agents_ask.py` `parse_ask`, `message_body`; `bin/lib.sh`
//! `_message_body`).
//!
//! Arguments and bodies are bytes, kept literally, like Python's
//! `os.fsencode` round trip of `sys.argv`.

use crate::ids;
use std::io;

/// What `parse_ask` tells the bash caller. Every variant is written as
/// NUL-terminated fields by [`Ask::encode`].
#[derive(Debug, PartialEq, Eq)]
pub enum Ask {
    Help,
    Usage,
    /// `--from` as the last argument: the caller exits 1 without a message.
    Error,
    /// The fourteen fields after `send`, in the order `bin/tmux-ask` reads them.
    Send(Vec<Vec<u8>>),
}

impl Ask {
    /// The parser's stdout: each field followed by one NUL.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut field = |bytes: &[u8]| {
            out.extend_from_slice(bytes);
            out.push(0);
        };
        match self {
            Ask::Help => field(b"help"),
            Ask::Usage => field(b"usage"),
            Ask::Error => field(b"error"),
            Ask::Send(fields) => {
                field(b"send");
                for f in fields {
                    field(f);
                }
            }
        }
        out
    }
}

/// Options that take a value, with the noun their error names.
fn needs(arg: &[u8]) -> Option<&'static str> {
    Some(match arg {
        b"--request-id" | b"--mission" => "an ID",
        b"--summary" => "text",
        b"--message-file" => "a path",
        b"--from" => "a name",
        _ => return None,
    })
}

type Values<'a> = Vec<(&'a [u8], &'a [u8])>;

fn lookup<'a>(values: &Values<'a>, key: &[u8]) -> Option<&'a [u8]> {
    values.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// The `tmux-ask` options before the message text.
#[derive(Default)]
struct Scan<'a> {
    values: Values<'a>,
    flags: Vec<&'a [u8]>,
    target: &'a [u8],
    /// The index of the first message word.
    rest: usize,
}

/// How the option scan ends: an early answer, or the options read.
enum Scanned<'a> {
    Done(Ask),
    Options(Scan<'a>),
}

impl<'a> Scan<'a> {
    fn read(args: &[&'a [u8]], notes: &mut impl FnMut(&str)) -> Result<Scanned<'a>, String> {
        let mut scan = Scan::default();
        let mut i = 0;
        while i < args.len() {
            let arg = args[i];
            i += 1;
            if arg == b"-h" || arg == b"--help" {
                return Ok(Scanned::Done(Ask::Help));
            }
            if arg == b"--" {
                break;
            }
            if let Some(noun) = needs(arg) {
                if let Some(done) = scan.value(args, i, noun, notes)? {
                    return Ok(Scanned::Done(done));
                }
                i += 1;
            } else if matches!(arg, b"--reply" | b"--notice" | b"--note" | b"--any") {
                if !scan.flags.contains(&arg) {
                    scan.flags.push(arg);
                }
            } else if arg.starts_with(b"-") {
                return Ok(Scanned::Done(Ask::Usage));
            } else if scan.target.is_empty() {
                scan.target = arg;
            } else {
                i -= 1;
                break;
            }
        }
        scan.rest = i;
        Ok(Scanned::Options(scan))
    }

    /// The option at `args[i - 1]` and its value at `args[i]`.
    fn value(
        &mut self,
        args: &[&'a [u8]],
        i: usize,
        noun: &str,
        notes: &mut impl FnMut(&str),
    ) -> Result<Option<Ask>, String> {
        let arg = args[i - 1];
        let name = String::from_utf8_lossy(arg);
        if arg == b"--from" && i == args.len() {
            return Ok(Some(Ask::Error));
        }
        if i == args.len() || (args[i].is_empty() && (arg == b"--summary" || arg == b"--mission")) {
            return Err(format!("{name} needs {noun}"));
        }
        if (arg == b"--summary" || arg == b"--message-file") && lookup(&self.values, arg).is_some()
        {
            return Err(format!("{name} may only be used once"));
        }
        if arg == b"--request-id" {
            notes("tmux-ask: --request-id is no longer needed");
        }
        match self.values.iter_mut().find(|(k, _)| *k == arg) {
            Some(slot) => slot.1 = args[i],
            None => self.values.push((arg, args[i])),
        }
        Ok(None)
    }

    fn flag(&self, name: &[u8]) -> bool {
        self.flags.contains(&name)
    }

    /// The message kind and the log it goes to.
    fn kind(&self) -> (&'static [u8], &'static [u8]) {
        if self.flag(b"--note") {
            (b"note", b"note")
        } else if self.flag(b"--notice") {
            (b"notice", b"note")
        } else if self.flag(b"--reply") {
            (b"reply", b"report")
        } else {
            (b"request", b"request")
        }
    }
}

/// Parse `tmux-ask` arguments. `Err` holds the text after `tmux-ask: `.
/// `notes` receives each deprecation note as it is met, before any later
/// error, like Python's `print(..., file=sys.stderr)`. `token` draws the
/// message token and is called only for a send, like `message_id`.
pub fn parse_ask(
    args: &[&[u8]],
    mut notes: impl FnMut(&str),
    token: impl FnOnce() -> io::Result<String>,
) -> Result<Ask, String> {
    let scan = match Scan::read(args, &mut notes)? {
        Scanned::Done(ask) => return Ok(ask),
        Scanned::Options(scan) => scan,
    };
    let flag = |name: &[u8]| scan.flag(name);
    let value = |key: &[u8]| lookup(&scan.values, key).unwrap_or(b"");
    if scan.target.is_empty() && !flag(b"--reply") {
        return Ok(Ask::Usage);
    }
    if flag(b"--note") && (flag(b"--reply") || flag(b"--notice")) {
        return Err("--note conflicts with --reply and --notice".into());
    }
    let positional = scan.rest < args.len();
    let file = lookup(&scan.values, b"--message-file").is_some();
    let summary = value(b"--summary");
    if !summary.is_empty() && file && positional {
        return Err("--summary with --message-file cannot also take positional text".into());
    }
    let (kind, log) = scan.kind();
    let token = token().map_err(|e| format!("cannot draw a message ID: {e}"))?;
    let retain = !summary.is_empty() || (file && positional);
    let pointer = if retain {
        format!("\nRead the full message here: tmux-read {token}")
    } else {
        String::new()
    };
    let bit = |b: bool| if b { b"1".to_vec() } else { b"0".to_vec() };
    let message = args[scan.rest..].join(&b' ');
    Ok(Ask::Send(vec![
        scan.target.to_vec(),
        value(b"--from").to_vec(),
        value(b"--mission").to_vec(),
        kind.to_vec(),
        log.to_vec(),
        bit(flag(b"--reply")),
        bit(flag(b"--any")),
        bit(file),
        value(b"--message-file").to_vec(),
        summary.to_vec(),
        bit(positional),
        message,
        token.into_bytes(),
        pointer.into_bytes(),
    ]))
}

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

    fn parse(args: &[&str]) -> (Result<Ask, String>, Vec<String>) {
        let bytes: Vec<&[u8]> = args.iter().map(|a| a.as_bytes()).collect();
        let mut notes = Vec::new();
        let result = parse_ask(
            &bytes,
            |n| notes.push(n.to_string()),
            || Ok(TOKEN.to_string()),
        );
        (result, notes)
    }

    fn send(args: &[&str]) -> Vec<String> {
        match parse(args).0 {
            Ok(Ask::Send(f)) => f
                .into_iter()
                .map(|b| String::from_utf8(b).unwrap())
                .collect(),
            other => panic!("{other:?}"),
        }
    }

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
    fn simple_request() {
        assert_eq!(
            send(&["codex", "hello", "there"]),
            [
                "codex",
                "",
                "",
                "request",
                "request",
                "0",
                "0",
                "0",
                "",
                "",
                "1",
                "hello there",
                TOKEN,
                ""
            ]
        );
    }

    #[test]
    fn options_and_kinds() {
        let f = send(&[
            "--from",
            "me",
            "--any",
            "--reply",
            "x",
            "--mission",
            "M1",
            "body",
        ]);
        assert_eq!(f[..8], ["x", "me", "M1", "reply", "report", "1", "1", "0"]);
        assert_eq!(send(&["--notice", "x", "y"])[3..5], ["notice", "note"]);
        assert_eq!(send(&["--note", "x", "y"])[3..5], ["note", "note"]);
        assert_eq!(send(&["--note", "--any", "x"])[3], "note");
    }

    #[test]
    fn nameless_reply_and_separator() {
        let f = send(&["--reply", "--", "body", "more"]);
        assert_eq!(f[0], "");
        assert_eq!(f[10..12], ["1", "body more"]);
        let f = send(&["--reply"]);
        assert_eq!(f[10..12], ["0", ""]);
        // Options after the first message word are message text.
        let f = send(&["x", "a", "--reply"]);
        assert_eq!((f[3].as_str(), f[11].as_str()), ("request", "a --reply"));
    }

    #[test]
    fn summary_and_file_pointer() {
        let f = send(&["--summary", "short", "x", "full"]);
        assert_eq!(f[9], "short");
        assert_eq!(
            f[13],
            format!("\nRead the full message here: tmux-read {TOKEN}")
        );
        let f = send(&["--message-file", "p", "x"]);
        assert_eq!(
            (f[7].as_str(), f[8].as_str(), f[13].as_str()),
            ("1", "p", "")
        );
        let f = send(&["--message-file", "p", "x", "summary"]);
        assert!(f[13].ends_with(TOKEN));
        let f = send(&["--message-file", "", "x"]);
        assert_eq!((f[7].as_str(), f[8].as_str()), ("1", ""));
    }

    #[test]
    fn help_usage_error() {
        assert_eq!(parse(&["x", "--help"]).0, Ok(Ask::Help));
        assert_eq!(parse(&["-h"]).0, Ok(Ask::Help));
        assert_eq!(parse(&[]).0, Ok(Ask::Usage));
        assert_eq!(parse(&["-x"]).0, Ok(Ask::Usage));
        assert_eq!(parse(&["-"]).0, Ok(Ask::Usage));
        assert_eq!(parse(&["--any"]).0, Ok(Ask::Usage));
        assert_eq!(parse(&["x", "--from"]).0, Ok(Ask::Error));
        // An empty word never becomes the target.
        assert_eq!(parse(&[""]).0, Ok(Ask::Usage));
        assert_eq!(send(&["", "x", "y"])[0], "x");
    }

    #[test]
    fn errors() {
        let err = |args: &[&str]| parse(args).0.unwrap_err();
        assert_eq!(err(&["x", "--summary"]), "--summary needs text");
        assert_eq!(err(&["--summary", "", "x"]), "--summary needs text");
        assert_eq!(err(&["--mission", "", "x"]), "--mission needs an ID");
        assert_eq!(err(&["--message-file"]), "--message-file needs a path");
        assert_eq!(err(&["--request-id"]), "--request-id needs an ID");
        assert_eq!(
            err(&["--summary", "a", "--summary", "b"]),
            "--summary may only be used once"
        );
        assert_eq!(
            err(&["--message-file", "a", "--message-file", "b"]),
            "--message-file may only be used once"
        );
        assert_eq!(
            err(&["--note", "--reply", "x"]),
            "--note conflicts with --reply and --notice"
        );
        assert_eq!(
            err(&["--summary", "s", "--message-file", "f", "x", "body"]),
            "--summary with --message-file cannot also take positional text"
        );
    }

    #[test]
    fn repeated_values_and_deprecation_note() {
        let (r, notes) = parse(&["--request-id", "r1", "--from", "a", "--from", "b", "x", "m"]);
        let Ok(Ask::Send(f)) = r else { panic!() };
        assert_eq!(f[1], b"b");
        assert_eq!(notes, ["tmux-ask: --request-id is no longer needed"]);
        // The note is printed even when a later argument fails.
        let (r, notes) = parse(&["--request-id", "r", "--summary"]);
        assert!(r.is_err());
        assert_eq!(notes.len(), 1);
    }

    #[test]
    fn token_drawn_only_for_send() {
        let r = parse_ask(&[b"-x"], |_| {}, || panic!("drawn"));
        assert_eq!(r, Ok(Ask::Usage));
    }

    #[test]
    fn encode_frames_with_nul() {
        assert_eq!(Ask::Help.encode(), b"help\0");
        assert_eq!(
            Ask::Send(vec![b"a".to_vec(), Vec::new()]).encode(),
            b"send\0a\0\0"
        );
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
    fn mode_and_log() {
        for (mode, kind, log) in [
            (&[][..], "request", "request"),
            (&["--reply"][..], "reply", "report"),
            (&["--notice"][..], "notice", "note"),
            (&["--note"][..], "note", "note"),
            (&["--notice", "--reply"][..], "notice", "note"),
        ] {
            let mut args = mode.to_vec();
            args.extend(["peer", "--", "literal", "--reply\n"]);
            let f = send(&args);
            assert_eq!(f[3..5], [kind, log]);
            assert_eq!(f[11], "literal --reply\n");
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
