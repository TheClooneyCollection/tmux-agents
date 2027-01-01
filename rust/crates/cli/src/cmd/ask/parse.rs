use super::super::arguments::messaging::{self as cli, ordered, ordered::End};
use clap::ArgMatches;
use std::{
    ffi::{OsStr, OsString},
    io,
    os::unix::ffi::OsStrExt,
};
/// What `parse_ask` tells the bash caller. Every variant is written as
/// NUL-terminated fields by [`Ask::encode`].
#[derive(Debug, PartialEq, Eq)]
pub enum Ask {
    Help,
    Usage,
    /// `--from` as the last argument: the caller exits 1 without a message.
    Error,
    /// `--version`: the line to print.
    Version(String),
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
            Ask::Version(line) => field(line.as_bytes()),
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
const VALUED: [(&str, &str); 5] = [
    ("request-id", "an ID"),
    ("mission", "an ID"),
    ("summary", "text"),
    ("message-file", "a path"),
    ("from", "a name"),
];

/// A deprecation note, or where parsing stops.
enum Event {
    Note,
    Stop(Result<Ask, String>),
}

/// What the option words meet, with where each is met.
fn events(m: &ArgMatches, end: &End, args: &[OsString]) -> Vec<(usize, Event)> {
    let mut events = Vec::new();
    for (id, noun) in VALUED {
        for (n, (at, value)) in ordered::values(m, id).into_iter().enumerate() {
            let event = match id {
                "request-id" => Event::Note,
                "summary" | "mission" if value.is_empty() => {
                    Event::Stop(Err(format!("--{id} needs {noun}")))
                }
                "summary" | "message-file" if n > 0 => {
                    Event::Stop(Err(format!("--{id} may only be used once")))
                }
                _ => continue,
            };
            events.push((at, event));
        }
    }
    let stop = match end {
        End::Missing(at) if args[*at] == "--from" => Ok(Ask::Error),
        End::Missing(at) => {
            let id = args[*at].to_string_lossy();
            let noun = VALUED.iter().find(|(k, _)| id.get(2..) == Some(k));
            Err(format!("{id} needs {}", noun.map_or("", |(_, n)| n)))
        }
        End::Bad(..) => Ok(Ask::Usage),
        End::Help(_) => Ok(Ask::Help),
        End::Version(_, line) => Ok(Ask::Version(line.clone())),
        _ => return events,
    };
    events.push((end.at(), Event::Stop(stop)));
    events
}

/// The message kind and the log it goes to.
fn kind(m: &ArgMatches) -> (&'static [u8], &'static [u8]) {
    if m.get_flag("note") {
        (b"note", b"note")
    } else if m.get_flag("notice") {
        (b"notice", b"note")
    } else if m.get_flag("reply") {
        (b"reply", b"report")
    } else {
        (b"request", b"request")
    }
}

/// The options, or the answer they stop at. An empty word never becomes
/// the target.
fn options(
    args: &[OsString],
    notes: &mut impl FnMut(&str),
) -> Result<Result<(ArgMatches, End), Ask>, String> {
    let mut named = false;
    let keep = |word: &OsStr, _: &[&OsStr]| {
        let keep = !named;
        named |= !word.is_empty();
        keep
    };
    let cmd = cli::ask()
        .mut_arg("NAME", |a| a.num_args(0..))
        .mut_arg("MESSAGE", |a| a.last(true));
    let (m, end) = ordered::parse(cmd, args, &[], keep);
    let mut met = events(&m, &end, args);
    met.sort_by_key(|(at, _)| *at);
    for (at, event) in met {
        match event {
            Event::Note => notes("tmux-ask: --request-id is no longer needed"),
            Event::Stop(stop) => {
                if matches!(end, End::Bad(bad, true) if bad == at) {
                    ordered::explain(cli::ask(), &args[at]);
                }
                return stop.map(Err);
            }
        }
    }
    Ok(Ok((m, end)))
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
    let words: Vec<OsString> = args.iter().map(|a| OsStr::from_bytes(a).into()).collect();
    let (m, end) = match options(&words, &mut notes)? {
        Ok(parsed) => parsed,
        Err(ask) => return Ok(ask),
    };
    let flag = |id: &str| m.get_flag(id);
    let value = |id: &str| ordered::value(&m, id).map_or(&b""[..], |v| v.as_bytes());
    // Empty words before the target are kept with it; it comes last.
    let target = value("NAME");
    if target.is_empty() && !flag("reply") {
        return Ok(Ask::Usage);
    }
    if flag("note") && (flag("reply") || flag("notice")) {
        return Err("--note conflicts with --reply and --notice".into());
    }
    let rest = end.at() + usize::from(matches!(end, End::Dash(_)));
    let positional = rest < args.len();
    let file = ordered::value(&m, "message-file").is_some();
    let summary = value("summary");
    if !summary.is_empty() && file && positional {
        return Err("--summary with --message-file cannot also take positional text".into());
    }
    let (kind, log) = kind(&m);
    let token = token().map_err(|e| format!("cannot draw a message ID: {e}"))?;
    let retain = !summary.is_empty() || (file && positional);
    let pointer = if retain {
        format!("\nRead the full message here: tmux-read {token}")
    } else {
        String::new()
    };
    let bit = |b: bool| if b { b"1".to_vec() } else { b"0".to_vec() };
    let message = args[rest..].join(&b' ');
    Ok(Ask::Send(vec![
        target.to_vec(),
        value("from").to_vec(),
        value("mission").to_vec(),
        kind.to_vec(),
        log.to_vec(),
        bit(flag("reply")),
        bit(flag("any")),
        bit(file),
        value("message-file").to_vec(),
        summary.to_vec(),
        bit(positional),
        message,
        token.into_bytes(),
        pointer.into_bytes(),
    ]))
}
#[cfg(test)]
mod tests {
    use super::*;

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
    fn version_and_the_first_problem_met() {
        let line = format!("tmux-ask {}\n", crate::version::text());
        assert_eq!(parse(&["--version"]).0, Ok(Ask::Version(line.clone())));
        assert_eq!(parse(&["x", "-V", "--bogus=1"]).0, Ok(Ask::Version(line)));
        let err = |args: &[&str]| parse(args).0;
        assert_eq!(
            err(&["--summary", "", "--help"]),
            Err("--summary needs text".into())
        );
        assert_eq!(err(&["--help", "--summary", ""]), Ok(Ask::Help));
        assert_eq!(
            err(&["--summary", "", "--bogus"]),
            Err("--summary needs text".into())
        );
        let (r, notes) = parse(&["--summary", "", "--request-id", "r", "x"]);
        assert_eq!((r.is_err(), notes.len()), (true, 0));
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
}
