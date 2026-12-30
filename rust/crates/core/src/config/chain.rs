//! Chain argv parsing and recovery of unambiguous fields from flattened ps output.
use super::{
    profiles::{canonical, ROLES},
    projects::Bytes,
};

fn role_name(role: &[u8]) -> Result<&[u8], Bytes> {
    let name = canonical(role);
    if ROLES.contains(&name) {
        Ok(name)
    } else {
        Err([b"unknown chain role '", role, b"'"].concat())
    }
}

pub fn parse(action: &[u8], args: &[Bytes]) -> Result<Vec<Bytes>, Bytes> {
    let claim = action == b"role";
    if !claim && args.first().is_some_and(|a| a == b"set") {
        return parse_set(args);
    }
    let Some(o) = options(args, claim)? else {
        return Ok(vec![b"help".to_vec()]);
    };
    if claim {
        if o.role.is_empty() {
            return Err(b"usage: tmux-agents role ROLE [--from ME]".to_vec());
        }
        return Ok(vec![
            b"claim".to_vec(),
            role_name(o.role)?.to_vec(),
            o.caller.to_vec(),
        ]);
    }
    let flag = |key: &[u8]| vec![b'0' + u8::from(o.flags.contains(&key))];
    let mut out = vec![
        b"query".to_vec(),
        o.role.to_vec(),
        o.caller.to_vec(),
        flag(b"--sources"),
        flag(b"--args"),
    ];
    out.extend(o.overrides);
    Ok(out)
}

/// `chain set ROLE AGENT [-- ARGS]`.
fn parse_set(args: &[Bytes]) -> Result<Vec<Bytes>, Bytes> {
    let [_, role, agent, tail @ ..] = args else {
        return Err(b"set requires ROLE AGENT [-- ARGS]".to_vec());
    };
    let role = role_name(role)?;
    if agent.is_empty() {
        return Err(b"agent must not be empty".to_vec());
    }
    if tail.first().is_some_and(|a| a != b"--") {
        return Err(b"agent arguments must follow --".to_vec());
    }
    let options = tail.get(1..).unwrap_or_default();
    if options.iter().any(|a| {
        a.is_empty()
            || String::from_utf8_lossy(a)
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, '\x1c'..='\x1f'))
    }) {
        return Err(b"role args are space-separated without quoting; each argument must be nonempty and contain no whitespace".to_vec());
    }
    if agent.iter().any(|b| b"\t\n\r".contains(b)) {
        return Err(b"role values must not contain tab, LF or CR".to_vec());
    }
    Ok(vec![
        b"set".to_vec(),
        role.to_vec(),
        agent.clone(),
        if options.is_empty() {
            b"none".to_vec()
        } else {
            options.join(&b' ')
        },
    ])
}

/// The role, caller, flags and role overrides of a chain or role command.
#[derive(Default)]
struct Options<'a> {
    role: &'a [u8],
    caller: &'a [u8],
    flags: Vec<&'a [u8]>,
    overrides: Vec<Bytes>,
}

/// The next argument, which must be nonempty.
fn value<'a>(
    fields: &mut impl Iterator<Item = &'a [u8]>,
    missing: impl FnOnce() -> Bytes,
) -> Result<&'a [u8], Bytes> {
    fields.next().filter(|v| !v.is_empty()).ok_or_else(missing)
}

/// `None` when help was asked for.
fn options(args: &[Bytes], claim: bool) -> Result<Option<Options<'_>>, Bytes> {
    let mut o = Options::default();
    let mut fields = args.iter().map(Vec::as_slice);
    while let Some(arg) = fields.next() {
        match arg {
            b"-h" | b"--help" => return Ok(None),
            b"--from" => {
                let value = value(&mut fields, || b"--from needs a name".to_vec())?;
                if !claim && !o.caller.is_empty() {
                    return Err(b"duplicate --from".to_vec());
                }
                o.caller = value;
            }
            _ if claim => {
                if arg.starts_with(b"-") {
                    return Err([b"unknown option: ", arg].concat());
                }
                if !o.role.is_empty() {
                    return Err(b"expected one ROLE".to_vec());
                }
                o.role = arg;
            }
            b"--args" | b"--sources" => {
                if o.flags.contains(&arg) {
                    return Err([b"duplicate ", arg].concat());
                }
                o.flags.push(arg)
            }
            _ if arg
                .strip_prefix(b"--")
                .is_some_and(|r| ROLES.contains(&canonical(r))) =>
            {
                let agent = value(&mut fields, || [arg, b" needs an agent"].concat())?;
                o.overrides.extend([arg.to_vec(), agent.to_vec()]);
            }
            _ if ROLES.contains(&canonical(arg)) => {
                if !o.role.is_empty() {
                    return Err(b"select only one chain role".to_vec());
                }
                o.role = arg;
            }
            _ => return Err([b"unknown chain role or argument '", arg, b"'"].concat()),
        }
    }
    Ok(Some(o))
}

fn base64(data: &[u8]) -> Bytes {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Bytes::new();
    for part in data.chunks(3) {
        let mut buf = [0; 4];
        buf[1..=part.len()].copy_from_slice(part);
        let n = u32::from_be_bytes(buf);
        for i in 0..4 {
            out.push(if i > part.len() {
                b'='
            } else {
                TABLE[((n >> (18 - i * 6)) & 63) as usize]
            })
        }
    }
    out
}

fn uuid(s: &[u8]) -> bool {
    s.len() == 36
        && s.iter().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                *c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}

pub fn process_fields(args: &[u8]) -> (Bytes, Bytes) {
    let mut model = Bytes::new();
    let mut sid = Bytes::new();
    let space = |b: u8| matches!(b, b' ' | 9..=13);
    for (i, &c) in args.iter().enumerate() {
        if c != b'-' || (i > 0 && !space(args[i - 1])) {
            continue;
        }
        let rest = &args[i..];
        let end = rest
            .iter()
            .position(|&b| space(b) || b == b'=')
            .unwrap_or(rest.len());
        let tail = &rest[end..];
        let value = match tail.first() {
            Some(b'=') => &tail[1..],
            Some(b' ' | b'\t') => {
                &tail[tail
                    .iter()
                    .position(|b| !matches!(b, b' ' | b'\t'))
                    .unwrap_or(tail.len())..]
            }
            _ => continue,
        };
        let value = value.split(|&b| space(b)).next().unwrap();
        match &rest[..end] {
            b"-m" | b"--model"
                if model.is_empty()
                    && !value.is_empty()
                    && value
                        .iter()
                        .all(|c| c.is_ascii_alphanumeric() || b"._:+-".contains(c)) =>
            {
                model = base64(&[b"--model\0", value, b"\0"].concat())
            }
            b"--resume" | b"--session-id" | b"-r" if sid.is_empty() && uuid(value) => {
                sid = value.to_ascii_lowercase()
            }
            _ => (),
        }
    }
    (model, sid)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse_args(action: &[u8], args: &[&[u8]]) -> Result<Vec<Bytes>, Bytes> {
        parse(action, &args.iter().map(|s| s.to_vec()).collect::<Vec<_>>())
    }
    #[test]
    fn chain_arguments() {
        assert_eq!(
            parse_args(b"role", &[b"secondary", b"--from", b"my pane"]).unwrap(),
            [b"claim".as_slice(), b"interface", b"my pane"]
        );
        let query = |args: &[&[u8]]| parse_args(b"chain-config", args);
        assert_eq!(
            query(&[b"set", b"worker", b"codex", b"--", b"--model", b"x"]).unwrap(),
            [b"set".as_slice(), b"worker", b"codex", b"--model x"]
        );
        assert_eq!(query(&[b"main", b"--from", b"x\xff"]).unwrap()[2], b"x\xff");
        for args in [
            &[b"set".as_slice(), b"main", b"codex", b"--", b"a b"][..],
            &[b"--from"],
            &[b"--args", b"--args"],
            &[b"unknown"],
        ] {
            assert!(query(args).is_err())
        }
    }
    #[test]
    fn process() {
        let sid = "AAAA1111-0000-2222-3333-ABCDEF123456";
        assert_eq!(
            process_fields(format!("claude -m=sonnet --resume {sid}").as_bytes()),
            (
                b"LS1tb2RlbABzb25uZXQA".to_vec(),
                sid.to_ascii_lowercase().into_bytes()
            )
        );
        for flag in ["-R", "--RESUME", "--SESSION-ID"] {
            assert_eq!(
                process_fields(format!("claude {flag} {sid}").as_bytes()),
                Default::default()
            )
        }
        assert_eq!(
            process_fields(b"claude --resume label --model \"two words\""),
            Default::default()
        );
    }
}
