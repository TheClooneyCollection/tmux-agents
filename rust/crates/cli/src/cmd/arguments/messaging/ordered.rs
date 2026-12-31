use super::{invalid, width};
use clap::{builder::OsStringValueParser, Command};
use std::ffi::OsString;
// Ask, spawn and report can stop at a literal tail or an early action.
// Parse one option at a time to preserve encounter order and byte values.
pub enum Step {
    Help,
    Invalid,
    Option(String, Option<OsString>),
}
pub fn ordered(cmd: Command) -> Command {
    cmd.no_binary_name(true).mut_args(|a| {
        if a.get_action().takes_values() {
            a.value_parser(OsStringValueParser::new())
        } else {
            a
        }
    })
}
pub fn step(cmd: &mut Command, words: &[OsString]) -> Step {
    let word = &words[0];
    if invalid(word) {
        return Step::Invalid;
    }
    let n = width(cmd, word);
    if n > words.len() {
        return Step::Option(word.to_string_lossy().into_owned(), None);
    }
    match cmd.try_get_matches_from_mut(&words[..n]) {
        Ok(mut m) => {
            let Some(id) = m
                .ids()
                .find(|k| {
                    m.value_source(k.as_str()) == Some(clap::parser::ValueSource::CommandLine)
                })
                .cloned()
            else {
                return Step::Invalid;
            };
            let value = if n == 2 {
                m.remove_one::<OsString>(id.as_str())
            } else {
                None
            };
            Step::Option(format!("--{id}"), value)
        }
        Err(e) if !e.use_stderr() => Step::Help,
        Err(e) => {
            let _ = e.print();
            Step::Invalid
        }
    }
}
