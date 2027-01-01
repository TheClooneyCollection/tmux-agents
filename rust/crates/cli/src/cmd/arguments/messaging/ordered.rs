use super::{invalid, width};
use clap::{builder::OsStringValueParser, parser::ValueSource, ArgAction, ArgMatches, Command};
use std::ffi::{OsStr, OsString};
// Ask, spawn and report take options first, then text that may look like
// options. `parse` cuts the option words off and hands them to clap whole;
// the caller takes the first problem by where it was met.

/// Where the option words end, as an index into the arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// Text, or nothing, from here on.
    Text(usize),
    /// `--` here.
    Dash(usize),
    /// The option here has no value after it.
    Missing(usize),
    /// The word here is no option; `true` when clap explains it.
    Bad(usize, bool),
    /// `-h` or `--help` here.
    Help(usize),
    /// `-V` or `--version` here, with the line to print.
    Version(usize, String),
    /// One of the caller's stop options here.
    Stop(usize),
}

impl End {
    pub fn at(&self) -> usize {
        match *self {
            End::Text(i) | End::Dash(i) | End::Missing(i) | End::Bad(i, _) => i,
            End::Help(i) | End::Version(i, _) | End::Stop(i) => i,
        }
    }
}

/// Values as raw bytes, every occurrence kept, so a caller can tell which
/// came first.
fn ordered(cmd: Command) -> Command {
    cmd.no_binary_name(true)
        .mut_args(|a| match a.get_action().takes_values() {
            true if a.is_positional() => a.value_parser(OsStringValueParser::new()),
            true => a
                .value_parser(OsStringValueParser::new())
                .action(ArgAction::Append),
            false => a,
        })
}

/// Clap's matches for the option words of `args`, and how they end. `keep`
/// says whether a word that is no option stays with them, given the options
/// seen so far.
pub fn parse(
    cmd: Command,
    args: &[OsString],
    stop: &[&str],
    keep: impl FnMut(&OsStr, &[&OsStr]) -> bool,
) -> (ArgMatches, End) {
    let mut cmd = ordered(cmd);
    let mut end = cut(&cmd, args, stop, keep);
    if let End::Version(_, line) = &mut end {
        *line = cmd.render_version();
    }
    let m = cmd
        .try_get_matches_from_mut(&args[..end.at()])
        .unwrap_or_else(|e| e.exit());
    (m, end)
}

fn known(cmd: &Command, word: &OsStr) -> bool {
    let name = word.to_str().and_then(|s| s.strip_prefix("--"));
    name.is_some_and(|name| cmd.get_arguments().any(|a| a.get_long() == Some(name)))
}

fn cut(
    cmd: &Command,
    args: &[OsString],
    stop: &[&str],
    mut keep: impl FnMut(&OsStr, &[&OsStr]) -> bool,
) -> End {
    let mut seen: Vec<&OsStr> = Vec::new();
    let mut i = 0;
    while let Some(word) = args.get(i) {
        if !word.as_encoded_bytes().starts_with(b"-") {
            if !keep(word, &seen) {
                return End::Text(i);
            }
            i += 1;
            continue;
        }
        match word.to_str() {
            Some("--") => return End::Dash(i),
            Some("-h" | "--help") => return End::Help(i),
            Some("-V" | "--version") => return End::Version(i, String::new()),
            Some(s) if stop.contains(&s) => return End::Stop(i),
            _ if invalid(word) || !known(cmd, word) => return End::Bad(i, !invalid(word)),
            _ => {}
        }
        let n = width(cmd, word);
        if i + n > args.len() {
            return End::Missing(i);
        }
        seen.push(word);
        i += n;
    }
    End::Text(i)
}

/// Clap's error for an unknown option word, on stderr.
pub fn explain(cmd: Command, word: &OsStr) {
    if let Err(e) = ordered(cmd).try_get_matches_from([word]) {
        let _ = e.print();
    }
}

/// The values of `id` with the argument index of each.
pub fn values<'m>(m: &'m ArgMatches, id: &str) -> Vec<(usize, &'m OsString)> {
    match (m.indices_of(id), m.get_many::<OsString>(id)) {
        // Clap counts a missing binary name, so its indices start at 1.
        (Some(at), Some(v)) => at.map(|i| i - 1).zip(v).collect(),
        _ => Vec::new(),
    }
}

/// The last value of `id`, if given.
pub fn value<'m>(m: &'m ArgMatches, id: &str) -> Option<&'m OsString> {
    m.get_many::<OsString>(id).and_then(|mut v| v.next_back())
}

/// The argument index of the last `id` given.
pub fn last_at(m: &ArgMatches, id: &str) -> Option<usize> {
    if m.value_source(id) != Some(ValueSource::CommandLine) {
        return None;
    }
    m.indices_of(id)
        .and_then(|mut at| at.next_back())
        .map(|i| i - 1)
}
