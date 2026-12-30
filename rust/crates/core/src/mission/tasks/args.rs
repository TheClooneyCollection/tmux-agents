//! `mission task` arguments, parsed as argparse parses them.

use super::super::cli::{valid, Args, Error, Result};

// Keep argparse's command-specific usage and option order.
const ADD: &str = r#"usage: tmux-agents mission task add [-h] [--from AUTHOR] [--task TASK]
                                    [--needs NEEDS] [--size {S,M,L}]
                                    [--doc DOC]
                                    mid title

positional arguments:
  mid
  title

optional arguments:
  -h, --help      show this help message and exit
  --from AUTHOR
  --task TASK
  --needs NEEDS
  --size {S,M,L}
  --doc DOC"#;
const IMPORT: &str = r#"usage: tmux-agents mission task import [-h] [--from AUTHOR] mid directory

positional arguments:
  mid
  directory

optional arguments:
  -h, --help     show this help message and exit
  --from AUTHOR"#;
const LIST: &str = r#"usage: tmux-agents mission task list [-h] [--from AUTHOR]
                                     [--open | --claimed | --done | --mine]
                                     [--tsv]
                                     mid

positional arguments:
  mid

optional arguments:
  -h, --help     show this help message and exit
  --from AUTHOR
  --open
  --claimed
  --done
  --mine
  --tsv"#;
const CLAIM: &str = r#"usage: tmux-agents mission task claim [-h] --from AUTHOR [--next] mid [tid]

positional arguments:
  mid
  tid

optional arguments:
  -h, --help     show this help message and exit
  --from AUTHOR
  --next"#;
const DONE: &str = r#"usage: tmux-agents mission task done [-h] [--from AUTHOR] mid tid [text]

positional arguments:
  mid
  tid
  text

optional arguments:
  -h, --help     show this help message and exit
  --from AUTHOR"#;
const RELEASE: &str = r#"usage: tmux-agents mission task release [-h] [--from AUTHOR] mid tid [text]

positional arguments:
  mid
  tid
  text

optional arguments:
  -h, --help     show this help message and exit
  --from AUTHOR"#;
const TASK: &str = r#"usage: tmux-agents mission task [-h] {add,import,list,claim,done,release} ...

positional arguments:
  {add,import,list,claim,done,release}

optional arguments:
  -h, --help            show this help message and exit"#;

fn help(action: &str) -> &'static str {
    match action {
        "add" => ADD,
        "import" => IMPORT,
        "list" => LIST,
        "claim" => CLAIM,
        "done" => DONE,
        "release" => RELEASE,
        _ => TASK,
    }
}
pub fn diagnostic(action: &str, message: &str) -> String {
    let usage = help(if message.starts_with("unrecognized arguments:") {
        ""
    } else {
        action
    })
    .split("\n\n")
    .next()
    .unwrap();
    let program = usage
        .trim_start_matches("usage: ")
        .split(" [-h]")
        .next()
        .unwrap();
    format!("{usage}\n{program}: error: {message}")
}

/// Required positionals and the most positionals each action takes.
fn arity(command: &str) -> Result<(&'static [&'static str], usize)> {
    Ok(match command {
        "add" => (&["mid", "title"], 2),
        "import" => (&["mid", "directory"], 2),
        "claim" => (&["mid"], 2),
        "list" => (&["mid"], 1),
        "done" | "release" => (&["mid", "tid"], 3),
        "-h" | "--help" => return Err(Error::Help(help("").into())),
        "" => {
            return Err(Error::Usage(
                "the following arguments are required: action".into(),
            ))
        }
        _ => {
            return Err(Error::Usage(format!(
                "argument action: invalid choice: '{command}' (choose from 'add', 'import', 'list', 'claim', 'done', 'release')"
            )))
        }
    })
}

/// One `--key[=value]` word; a value may come from the next word.
fn option<'a>(
    a: &mut Args<'a>,
    word: &'a str,
    it: &mut impl Iterator<Item = &'a str>,
) -> Result<()> {
    let command = a.command;
    let (key, val) = word
        .split_once('=')
        .map_or((word, None), |(k, v)| (k, Some(v)));
    if let Some(v) = val.filter(|_| {
        matches!(
            key,
            "--next" | "--mine" | "--tsv" | "--open" | "--claimed" | "--done"
        )
    }) {
        return Err(Error::Usage(format!(
            "argument {key}: ignored explicit argument '{v}'"
        )));
    }
    let value = match key {
        "--help" | "-h" => return Err(Error::Help(help(command).into())),
        "--open" | "--claimed" | "--done" | "--mine" if command == "list" => {
            if a.has("filter") && a.get("filter") != &key[2..] {
                return Err(Error::Usage(format!(
                    "argument {key}: not allowed with argument --{}",
                    a.get("filter")
                )));
            }
            a.options.insert("filter", &key[2..]);
            "1"
        }
        "--tsv" if command == "list" => "1",
        "--next" if command == "claim" => "1",
        _ if key == "--from"
            || command == "add" && matches!(key, "--task" | "--needs" | "--size" | "--doc") =>
        {
            let v = val
                .or_else(|| it.next().filter(|v| !v.starts_with("--")))
                .ok_or_else(|| Error::Usage(format!("argument {key}: expected one argument")))?;
            if key == "--size" && !matches!(v, "S" | "M" | "L") {
                return Err(Error::Usage(format!(
                    "argument --size: invalid choice: '{v}' (choose from 'S', 'M', 'L')"
                )));
            }
            v
        }
        _ => return Err(Error::Usage(format!("unrecognized arguments: {word}"))),
    };
    a.options.insert(key, value);
    Ok(())
}

/// The checks argparse and the command make once every word is read.
fn check(a: &Args, required: &[&str], max: usize) -> Result<()> {
    let command = a.command;
    let mut missing: Vec<_> = required.iter().copied().skip(a.args.len()).collect();
    if command == "claim" && !a.has("--from") {
        missing.push("--from")
    }
    if !missing.is_empty() {
        return Err(Error::Usage(format!(
            "the following arguments are required: {}",
            missing.join(", ")
        )));
    }
    if a.has("--next") && a.args.len() > 1 {
        return Err(Error::Usage(
            "argument --next: not allowed with argument tid".into(),
        ));
    }
    if a.args.len() > max {
        return Err(Error::Usage(format!(
            "unrecognized arguments: {}",
            a.args[max..].join(" ")
        )));
    }
    if a.options.get("--from") == Some(&"")
        || matches!(command, "done" | "release" | "claim") && a.args.get(1) == Some(&"")
    {
        return Err("empty agent or task ID".into());
    }
    Ok(())
}

pub fn parse(words: &[String]) -> Result<Args<'_>> {
    for w in words {
        valid(w, "argument")?
    }
    let mut it = words.iter().map(String::as_str);
    let command = it.next().unwrap_or("");
    let mut a = Args {
        command,
        ..Args::default()
    };
    let (required, max) = arity(command)?;
    let mut literal = false;
    while let Some(word) = it.next() {
        if literal || !word.starts_with('-') || word == "-" {
            if a.has("--next") && a.args.len() == 1 {
                return Err(Error::Usage(
                    "argument tid: not allowed with argument --next".into(),
                ));
            }
            a.args.push(word);
            continue;
        }
        if word == "--" {
            literal = true;
            continue;
        }
        option(&mut a, word, &mut it)?;
    }
    check(&a, required, max)?;
    Ok(a)
}
