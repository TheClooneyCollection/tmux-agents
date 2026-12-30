//! `projects_canonical` and bash's `$PWD`.
use super::*;

/// `$PWD` as bash keeps it: the inherited value when it names the cwd.
pub(super) fn pwd() -> Bytes {
    let cwd = env::current_dir().unwrap_or_default();
    let real = cwd.canonicalize().ok();
    env::var_os("PWD")
        .filter(|p| p.as_bytes().starts_with(b"/") && Path::new(p).canonicalize().ok() == real)
        .unwrap_or_else(|| cwd.into_os_string())
        .into_vec()
}

/// `projects_canonical`: `(CDPATH='' cd -- PATH && pwd -P)`.
pub(super) fn canonical(path: &[u8]) -> Option<Bytes> {
    let home = var("HOME");
    let path = match path {
        b"~" => home,
        p if p.starts_with(b"~/") => [&home[..], b"/", &p[2..]].concat(),
        p => p.to_vec(),
    };
    match &path[..] {
        // `cd -` prints the new directory before pwd does.
        b"-" => {
            let old = Some(var("OLDPWD")).filter(|o| !o.is_empty())?;
            let logical = logical(&old)?;
            let real = physical(&logical)?;
            Some([&logical[..], b"\n", &real[..]].concat())
        }
        b"" => physical(b"."),
        _ => logical(&path)
            .and_then(|p| physical(&p))
            .or_else(|| physical(&path)),
    }
}

/// `cd -L`'s spelling: `$PWD/PATH` with `.` and `..` removed, each
/// directory before a `..` checked.
pub(super) fn logical(path: &[u8]) -> Option<Bytes> {
    let full = match path.starts_with(b"/") {
        true => path.to_vec(),
        false => [&pwd()[..], b"/", path].concat(),
    };
    let mut out = Bytes::new();
    let parts = full.split(|&b| b == b'/');
    for part in parts.filter(|p| !p.is_empty() && *p != b".") {
        if part != b".." {
            out.extend([b"/", part].concat());
            continue;
        }
        if !out.is_empty() && !Path::new(os(&out)).is_dir() {
            return None;
        }
        out.truncate(out.iter().rposition(|&b| b == b'/').unwrap_or(0));
    }
    Some(if out.is_empty() { b"/".to_vec() } else { out })
}

/// `cd` then `pwd -P`: a searchable directory's real path.
fn physical(path: &[u8]) -> Option<Bytes> {
    let real = Path::new(os(path)).canonicalize().ok()?;
    let c = CString::new(real.as_os_str().as_bytes()).ok()?;
    // SAFETY: access reads a NUL-terminated path and keeps no pointer.
    let searchable = unsafe { libc::access(c.as_ptr(), libc::X_OK) } == 0;
    (real.is_dir() && searchable).then(|| real.into_os_string().into_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_paths_resolve_dot_dot() {
        assert_eq!(logical(b"/tmp/./../tmp/").unwrap(), b"/tmp");
        assert_eq!(logical(b"/..").unwrap(), b"/");
        assert!(logical(b"/no-such-dir-for-chain-tests/..").is_none());
    }
}
