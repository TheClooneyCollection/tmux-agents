//! `tmux-agents-config`: chain fields, the projects file and the profile catalog.
pub(crate) mod catalog;
mod project;

use crate::units::Outcome;
use std::{
    ffi::{OsStr, OsString},
    io::{self, Read, Write},
    os::unix::ffi::OsStrExt,
    path::Path,
    process::ExitCode,
};
use ta_core::config::{
    chain,
    projects::{Bytes, Error},
};
use ta_store::atomic::{replace, ReplaceError};

type Output = Result<(u8, Bytes), Error>;

fn path(b: &[u8]) -> &Path {
    Path::new(OsStr::from_bytes(b))
}

fn io_error(p: &Path, e: io::Error) -> Error {
    let code = e.raw_os_error().unwrap_or(255) as u8;
    let msg = e.to_string();
    let reason = msg.split(" (os error ").next().unwrap();
    Error {
        code,
        stderr: [p.as_os_str().as_bytes(), b": ", reason.as_bytes(), b"\n"].concat(),
    }
}

fn publish(p: &Path, data: &[u8], mode: Option<u32>) -> Result<(), Error> {
    replace(p, data, None, mode).map_err(|e| match e {
        ReplaceError::TemporaryRecordError(e) | ReplaceError::Io(e) => io_error(p, e),
    })
}

fn stdin() -> Result<Bytes, Error> {
    let mut buf = Bytes::new();
    io::stdin()
        .read_to_end(&mut buf)
        .map_err(|e| io_error(Path::new("None"), e))?;
    Ok(buf)
}

pub(super) fn chain_fields(action: &[u8], args: &[Bytes]) -> Result<Vec<Bytes>, Error> {
    chain::parse(action, args).map_err(|msg| Error {
        code: 1,
        stderr: [b"tmux-agents-", action, b": ", &msg, b"\n"].concat(),
    })
}

fn dispatch(action: &[u8], args: &[Bytes]) -> Output {
    let out = match action {
        b"project" => return project::project(args),
        b"profile" => catalog::catalog(args)?,
        b"process" => {
            let (model, sid) = chain::process_fields(&stdin()?);
            [model.as_slice(), b"|", &sid, b"\n"].concat()
        }
        _ => {
            let mut fields = chain_fields(action, args)?;
            fields.extend([b"ok".to_vec(), Bytes::new()]);
            fields.join(&0)
        }
    };
    Ok((0, out))
}

pub fn run(args: &[OsString]) -> Outcome {
    let Some((action, args)) = args.split_first() else {
        return Some(ExitCode::FAILURE);
    };
    let args: Vec<_> = args.iter().map(|s| s.as_bytes().to_vec()).collect();
    Some(match dispatch(action.as_bytes(), &args) {
        Ok((code, data)) => {
            let _ = io::stdout().write_all(&data);
            ExitCode::from(code)
        }
        Err(e) => {
            let _ = io::stderr().write_all(&e.stderr);
            ExitCode::from(e.code)
        }
    })
}

#[test]
fn raw_chain_caller() {
    let args = [b"main".to_vec(), b"--from".to_vec(), b"x\xff".to_vec()];
    let (code, data) = dispatch(b"chain-config", &args).unwrap();
    assert_eq!(code, 0);
    assert_eq!(data, b"query\0main\0x\xff\x000\x000\0ok\0");
}
