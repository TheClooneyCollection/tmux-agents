//! Turn start and end rules, ported from `bin/turn-state.sh` and the turn,
//! tool and notify branches of `bin/tmux-agent-report`. Pure functions: the
//! caller reads pane options, asks for a plan and applies it in order.

use crate::json::{self, Value};

/// A tmux-ask header: `[KIND from A to B via tmux-ask]`, with an optional
/// ` · m` plus 12 hex digits token before the `]` (the new form).
struct Header<'a> {
    kind: &'a str,
    from: &'a str,
    to: &'a str,
    token: Option<&'a str>,
    len: usize,
}

/// Perl `\S+`: a run of characters up to the first whitespace.
fn name(s: &str) -> Option<(&str, &str)> {
    let end = s.find(char::is_whitespace).unwrap_or(s.len());
    (end > 0).then(|| s.split_at(end))
}

fn header(s: &str) -> Option<Header<'_>> {
    let rest = s.strip_prefix('[')?;
    let kind = ["request", "reply", "notice"]
        .into_iter()
        .find(|k| rest.starts_with(k))?;
    let rest = rest[kind.len()..].strip_prefix(" from ")?;
    let (from, rest) = name(rest)?;
    let (to, rest) = name(rest.strip_prefix(" to ")?)?;
    let rest = rest.strip_prefix(" via tmux-ask")?;
    let tagged = rest.strip_prefix(" \u{b7} m").and_then(|t| {
        let hex = t.get(..12)?;
        let ok = hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        let after = t[12..].strip_prefix(']')?;
        // The token includes its leading `m`.
        ok.then(|| (&rest[" \u{b7} ".len()..rest.len() - after.len() - 1], after))
    });
    let (token, rest) = match tagged {
        Some((token, after)) => (Some(token), after),
        None => (None, rest.strip_prefix(']')?),
    };
    Some(Header {
        kind,
        from,
        to,
        token,
        len: s.len() - rest.len(),
    })
}

/// Every header in `s`, leftmost first. Matches cannot overlap: a name holds
/// no space, so a `[` inside a header never starts another.
fn headers(s: &str) -> impl Iterator<Item = Header<'_>> {
    s.match_indices('[').filter_map(|(i, _)| header(&s[i..]))
}

/// Perl's view of the top-level hook payload: `eval { decode_json } || {}`.
/// None when Perl dies on it (an array or `true` is not a hash). Other
/// scalars read as an empty hash.
fn top(input: &[u8]) -> Option<Vec<(String, Value)>> {
    match std::str::from_utf8(input).ok().and_then(json::parse) {
        Some(Value::Object(fields)) => Some(fields),
        Some(Value::Array(_) | Value::Bool(true)) => None,
        _ => Some(Vec::new()),
    }
}

fn get<'a>(fields: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// Perl stringification of a decoded value, `// ""` for undef. Reference
/// addresses are not reproducible; they only need to be non-empty.
fn perl_str(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::Bool(b)) => if *b { "1" } else { "0" }.into(),
        Some(Value::Number(n) | Value::String(n)) => n.clone(),
        Some(Value::Array(_)) => "ARRAY(0x0)".into(),
        Some(Value::Object(_)) => "HASH(0x0)".into(),
    }
}

/// Perl `print` of a character string without an output layer: Latin-1 when
/// every character fits a byte, UTF-8 otherwise.
fn perl_bytes(s: &str) -> Vec<u8> {
    if s.chars().any(|c| c as u32 > 0xff) {
        s.as_bytes().to_vec()
    } else {
        s.chars().map(|c| c as u8).collect()
    }
}

/// `IFS=<delim> read -r` into `n` variables from `$(...)` output: NULs are
/// dropped, only the first line is read, and the last variable takes the
/// rest, minus one trailing delimiter that ends its only field.
pub fn read_fields(output: &[u8], delim: u8, n: usize) -> Vec<Vec<u8>> {
    let line: Vec<u8> = output
        .iter()
        .copied()
        .filter(|&b| b != 0)
        .take_while(|&b| b != b'\n')
        .collect();
    let mut parts = line.splitn(n, |&b| b == delim);
    let mut fields: Vec<Vec<u8>> = (0..n)
        .map(|_| parts.next().unwrap_or(&[]).to_vec())
        .collect();
    if let Some(last) = fields.last_mut() {
        if last.last() == Some(&delim) && !last[..last.len() - 1].contains(&delim) {
            last.pop();
        }
    }
    fields
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptKind {
    Local,
    Notice,
    Message,
}

impl PromptKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PromptKind::Local => "local",
            PromptKind::Notice => "notice",
            PromptKind::Message => "message",
        }
    }
}

/// Unwrap `<pasted_content id="X">...</pasted_content id="X">` spanning the
/// whole prompt.
fn unwrap_pasted(p: &str) -> Option<&str> {
    let rest = p.strip_prefix("<pasted_content id=\"")?;
    let id = &rest[..rest.find('"')?];
    if id.is_empty() || id.contains(['\r', '\n']) {
        return None;
    }
    let body = rest[id.len()..].strip_prefix("\">")?;
    body.strip_suffix(&format!("</pasted_content id=\"{id}\">"))
}

/// Complete protocol messages only. Text outside matching markers belongs
/// to the user, including after a wrapper.
fn classify(prompt: &str) -> PromptKind {
    let mut p = prompt.trim();
    if let Some(body) = unwrap_pasted(p) {
        p = body;
    }
    p = p.trim();
    if p.is_empty() {
        return PromptKind::Local;
    }
    let mut kind = PromptKind::Notice;
    while !p.is_empty() {
        let Some(h) = header(p) else {
            return PromptKind::Local;
        };
        let rest = &p[h.len..];
        let Some(rest) = rest
            .strip_prefix("\r\n")
            .or_else(|| rest.strip_prefix('\n'))
        else {
            return PromptKind::Local;
        };
        let end = format!("[end of {} from {} to {}]", h.kind, h.from, h.to);
        let Some(at) = rest.find(&end) else {
            return PromptKind::Local;
        };
        if h.kind != "notice" {
            kind = PromptKind::Message;
        }
        p = rest[at + end.len()..].trim_start();
    }
    kind
}

fn is_uuid(s: &str) -> bool {
    let groups: Vec<&str> = s.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(g, n)| g.len() == n && g.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// `prompt_kind`: classify a Claude `UserPromptSubmit` payload and return its
/// session ID when it is a UUID. None when the Perl classifier dies, which
/// fails the hook.
pub fn prompt_kind(payload: &[u8]) -> Option<(PromptKind, String)> {
    let j = top(payload)?;
    let kind = match get(&j, "prompt") {
        Some(Value::String(p)) => classify(p),
        _ => PromptKind::Local,
    };
    let session = match get(&j, "session_id") {
        Some(Value::String(s)) if is_uuid(s) => s.clone(),
        _ => String::new(),
    };
    Some((kind, session))
}

/// A Codex notify payload's routing fields as `tmux-agent-report` reads them.
#[derive(Debug, PartialEq, Eq)]
pub struct Notify {
    pub kind: Vec<u8>,
    pub thread: Vec<u8>,
    pub to: Vec<u8>,
    pub last_words: Vec<u8>,
    pub user_input: Vec<u8>,
}

/// The bytes the notify parser prints; None when it fails (report exits 0).
pub fn notify_output(payload: &[u8]) -> Option<Vec<u8>> {
    let j = top(payload)?;
    let inputs = get(&j, "input-messages");
    let to = match inputs {
        Some(Value::Array(items)) => items
            .iter()
            .find_map(|m| match m {
                Value::String(s) => headers(s).next().map(|h| h.to),
                _ => None,
            })
            .unwrap_or(""),
        _ => "",
    };
    // Codex names a new session in a side thread whose whole answer is
    // {"title": ...}; that is not the agent ending a turn.
    let last = perl_str(get(&j, "last-assistant-message"));
    let titled = last.trim_start().starts_with('{')
        && matches!(json::parse(&last), Some(Value::Object(f)) if f.len() == 1 && f[0].0 == "title");
    let kind = if titled {
        "title".into()
    } else {
        perl_str(get(&j, "type"))
    };
    let mut words = String::new();
    let mut run = false;
    for c in last.chars() {
        if !c.is_whitespace() {
            words.push(c);
        } else if !run {
            words.push(' ');
        }
        run = c.is_whitespace();
    }
    let words: String = words.chars().take(80).collect();
    let user_input = matches!(inputs, Some(Value::Array(_))) && to.is_empty();
    let thread = perl_str(get(&j, "thread-id"));
    let flag = if user_input { "1" } else { "0" };
    Some(perl_bytes(&[&kind, &thread, to, &words, flag].join("\x1f")))
}

pub fn notify_fields(payload: &[u8]) -> Option<Notify> {
    let mut f = read_fields(&notify_output(payload)?, 0x1f, 5).into_iter();
    let mut next = || f.next().unwrap_or_default();
    Some(Notify {
        kind: next(),
        thread: next(),
        to: next(),
        last_words: next(),
        user_input: next(),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndMatch {
    /// `0`: the notify covers the latest delivery, or cannot tell.
    Current,
    /// `stale`: a newer delivery still has a turn to run.
    Stale,
    /// The matcher died and printed nothing.
    Failed,
}

/// Does a notify's `input-messages` hold the latest delivered token? Only
/// complete new-form header tokens count, never a substring or an empty ID.
pub fn end_match(payload: &[u8], latest: &[u8], rebound: &[u8]) -> EndMatch {
    let Some(j) = top(payload) else {
        return EndMatch::Failed;
    };
    let stale = |yes| {
        if yes {
            EndMatch::Stale
        } else {
            EndMatch::Current
        }
    };
    let inputs = match get(&j, "input-messages") {
        Some(Value::Array(inputs)) if !latest.is_empty() => inputs,
        _ => return stale(!latest.is_empty() && rebound == b"rebound"),
    };
    let seen = inputs.iter().any(|m| match m {
        Value::String(s) => headers(s).any(|h| h.token.is_some_and(|t| t.as_bytes() == latest)),
        _ => false,
    });
    stale(!seen)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndGuard {
    /// A newer delivery is still running: leave the turn open.
    Skip,
    /// End the turn, first unsetting `@last_delivered` when asked.
    Proceed { forget_delivered: bool },
}

/// The stale check at turn end. `payload` is the notify JSON, empty for a
/// Claude `Stop` hook; `rebound` is `rebound` after a thread change.
pub fn end_guard(payload: &[u8], latest: &[u8], rebound: &[u8]) -> EndGuard {
    if payload.is_empty() || end_match(payload, latest, rebound) != EndMatch::Stale {
        EndGuard::Proceed {
            forget_delivered: false,
        }
    } else if rebound == b"rebound" {
        EndGuard::Proceed {
            forget_delivered: true,
        }
    } else {
        EndGuard::Skip
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndPlan {
    /// `agent_set_wait PANE perm ""` before the transition.
    pub clear_perm: bool,
    /// `agent_turn_state` action: `end` or `end-attention`.
    pub action: &'static str,
    pub state: &'static str,
}

/// After `@turn_began` is unset: attention survives, otherwise the turn ends
/// idle at top level and done for a sub agent.
pub fn end_plan(state: &str, has_parent: bool, perm_since: &str) -> EndPlan {
    if state == "needs_you" {
        let action = if perm_since.is_empty() {
            "end"
        } else {
            "end-attention"
        };
        return EndPlan {
            clear_perm: false,
            action,
            state: "needs_you",
        };
    }
    EndPlan {
        clear_perm: true,
        action: "end",
        state: if has_parent { "done" } else { "idle" },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BeginEnd {
    /// A notice under a permission hook surfaces it: set `needs_you`.
    NeedsYou,
    /// Leave state and attention markers as they are.
    Keep,
    /// Unset `@explicit_needs_you` and `@asking`, clear the permission wait,
    /// set `working`.
    Working,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BeginPlan {
    pub unset_digest: bool,
    pub unset_activity: bool,
    pub set_began: bool,
    pub end: BeginEnd,
}

/// `_turn_begin`. `kind` is local, message, notice or a delivered kind;
/// `source` is prompt, delivery, tool or progress.
pub fn begin_plan(
    kind: &str,
    source: &str,
    state: &str,
    began: &str,
    perm_since: &str,
) -> BeginPlan {
    let end = if kind == "notice" && !perm_since.is_empty() {
        BeginEnd::NeedsYou
    } else if (kind == "notice" || source == "tool") && state == "needs_you" {
        // Notices and tools resume hook questions, but never clear explicit
        // user attention.
        BeginEnd::Keep
    } else {
        BeginEnd::Working
    };
    BeginPlan {
        // Claude also runs prompt hooks for pasted notices. Only actual user
        // input ends an uninterrupted digest sequence.
        unset_digest: source == "prompt" && kind == "local",
        unset_activity: matches!(source, "prompt" | "delivery"),
        set_began: (source == "tool" && began.is_empty())
            || (source == "prompt" && state != "working"),
        end,
    }
}

/// Turn events skip shell panes.
pub fn event_applies(shell: &str) -> bool {
    shell != "1"
}

/// Delivery starts a turn only on tracked Codex panes; Claude waits for its
/// prompt hook.
pub fn delivery_starts(tracked: &str, name_kind: &str) -> bool {
    tracked == "1" && name_kind == "codex"
}

/// A Claude `PreToolUse` payload for `AskUserQuestion`. Compact JSON puts
/// `tool_name` before `tool_input`, and quotes inside values are escaped, so
/// the first key match decides.
pub fn asks_question(payload: &[u8]) -> bool {
    const KEY: &[u8] = b"\"tool_name\":\"";
    let payload = payload.split(|&b| b == 0).next().unwrap_or(&[]);
    let find = |needle: &[u8]| payload.windows(needle.len()).position(|w| w == needle);
    let Some(at) = find(KEY).filter(|_| find(b"\"tool_name\":\"AskUserQuestion\"").is_some())
    else {
        return false;
    };
    payload[at + KEY.len()..].split(|&b| b == b'"').next() == Some(b"AskUserQuestion")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Start,
    End,
    Ask,
}

/// `#{@perm_since}|#{@asking}|#{@state}|#{@tracked}|#{@turn_began}`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub perm_since: Vec<u8>,
    pub asking: Vec<u8>,
    pub state: Vec<u8>,
    pub tracked: Vec<u8>,
    pub turn_began: Vec<u8>,
}

impl Marks {
    pub fn parse(output: &[u8]) -> Marks {
        let mut f = read_fields(output, b'|', 5).into_iter();
        let mut next = || f.next().unwrap_or_default();
        Marks {
            perm_since: next(),
            asking: next(),
            state: next(),
            tracked: next(),
            turn_began: next(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolStep {
    /// `turn_begin PANE message tool`.
    BeginTurn,
    /// `agent_set_wait PANE perm ""`.
    ClearPerm,
    /// `agent_set_state PANE working`.
    SetWorking,
    /// Set `@asking 1` and `@attention_since` to now.
    MarkAsking,
    /// `agent_set_state PANE needs_you`.
    SetNeedsYou,
    /// Unset `@asking`.
    UnsetAsking,
}

/// The tool hook steps, in order. `asking` is true for an `AskUserQuestion`
/// start; `explicit` is `@explicit_needs_you`, read only where the bash reads
/// it, after `BeginTurn` (which never clears it there). The marks are read
/// once, before `BeginTurn`, as the bash reads them.
pub fn tool_plan(tool: Tool, asking: bool, marks: &Marks, explicit: &str) -> Vec<ToolStep> {
    let mut steps = Vec::new();
    let mut state = marks.state.as_slice();
    let was_asking = marks.asking.as_slice();
    let asking = asking || tool == Tool::Ask;
    if tool == Tool::Start
        && marks.tracked == b"1"
        && (state == b"idle" || state == b"done" || marks.turn_began.is_empty())
    {
        steps.push(ToolStep::BeginTurn);
    }
    if !asking && marks.perm_since.is_empty() && was_asking.is_empty() {
        return steps;
    }
    let held = |state: &[u8]| state == b"needs_you" && explicit != "1";
    if !marks.perm_since.is_empty() {
        steps.push(ToolStep::ClearPerm);
        if held(state) && was_asking != b"1" {
            steps.push(ToolStep::SetWorking);
            state = b"working";
        }
    }
    if asking {
        // A question blocks on the user like a permission dialog. Only the
        // answer undoes the needs_you it set, never earlier attention.
        if state != b"needs_you" {
            steps.extend([ToolStep::MarkAsking, ToolStep::SetNeedsYou]);
        }
    } else if was_asking == b"1" {
        steps.push(ToolStep::UnsetAsking);
        if held(state) {
            steps.push(ToolStep::SetWorking);
        }
    }
    steps
}

/// `--perm on` skips a pane held by a question.
pub fn perm_on_applies(asking: &str) -> bool {
    asking != "1"
}

/// `--perm off` resumes work when the permission wait alone held attention.
pub fn perm_off_resumes(perm_since: &str, state: &str, explicit: &str, asking: &str) -> bool {
    !perm_since.is_empty() && state == "needs_you" && explicit != "1" && asking != "1"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::{dumps, Style};
    use BeginEnd::{Keep, NeedsYou, Working};
    use ToolStep::*;

    const TOKEN: &str = "m123456789abc";
    const SESSION: &str = "AAAAAAAA-BBBB-4CCC-8DDD-EEEEEEEEEEEE";

    fn body(kind: &str, token: &str) -> String {
        format!("[{kind} from sender to receiver via tmux-ask \u{b7} {token}]\nbody\n[end of {kind} from sender to receiver]")
    }

    fn old_body(kind: &str) -> String {
        body(kind, TOKEN).replace(&format!(" \u{b7} {TOKEN}"), "")
    }

    fn object(fields: &[(&str, Value)]) -> Vec<u8> {
        let fields = fields.iter().map(|(k, v)| (k.to_string(), v.clone()));
        dumps(&Value::Object(fields.collect()), Style::Default).into_bytes()
    }

    fn s(v: &str) -> Value {
        Value::String(v.into())
    }

    fn start(prompt: &str) -> PromptKind {
        prompt_kind(&object(&[("prompt", s(prompt))])).unwrap().0
    }

    fn session(id: &str) -> String {
        prompt_kind(&object(&[("prompt", s("user")), ("session_id", s(id))]))
            .unwrap()
            .1
    }

    /// request-hooks.sh `notify`: one input message, last words `finished`.
    fn notify(input: &str) -> Vec<u8> {
        object(&[
            ("type", s("agent-turn-complete")),
            ("thread-id", s("turn-test")),
            ("input-messages", Value::Array(vec![s(input)])),
            ("last-assistant-message", s("finished")),
        ])
    }

    fn marks(perm: &str, asking: &str, state: &str, began: &str) -> Marks {
        Marks::parse(format!("{perm}|{asking}|{state}|1|{began}").as_bytes())
    }

    fn plan(kind: &str, source: &str, state: &str) -> BeginPlan {
        begin_plan(kind, source, state, "", "")
    }

    fn proceed(forget_delivered: bool) -> EndGuard {
        EndGuard::Proceed { forget_delivered }
    }

    #[test]
    fn request_delivery_starts_codex() {
        assert!(delivery_starts("1", "codex"));
        assert_eq!(plan("request", "delivery", "idle").end, Working);
    }

    #[test]
    fn reply_and_notice_start_codex() {
        for kind in ["reply", "notice"] {
            assert_eq!(plan(kind, "delivery", "idle").end, Working);
        }
    }

    #[test]
    fn old_notify_cannot_finish_newer_delivery() {
        let first = notify(&body("request", "m000000000001"));
        assert_eq!(end_guard(&first, b"m000000000002", b""), EndGuard::Skip);
    }

    #[test]
    fn matched_notify_finishes_subagent() {
        let second = notify(&body("request", "m000000000002"));
        assert_eq!(end_guard(&second, b"m000000000002", b""), proceed(false));
        assert_eq!(end_plan("working", true, "").state, "done");
    }

    #[test]
    fn notify_without_inputs_ends_turn() {
        let payload = br#"{"type":"agent-turn-complete","thread-id":"turn-test"}"#;
        assert_eq!(end_match(payload, TOKEN.as_bytes(), b""), EndMatch::Current);
    }

    #[test]
    fn empty_latest_token_ends_turn() {
        assert_eq!(
            end_guard(&notify(&body("request", TOKEN)), b"", b""),
            proceed(false)
        );
    }

    #[test]
    fn claude_delivery_waits_for_prompt_hook() {
        assert!(!delivery_starts("1", "claude"));
    }

    #[test]
    fn claude_prompt_starts_turn() {
        assert_eq!(start(&body("request", TOKEN)), PromptKind::Message);
        let p = plan("message", "prompt", "idle");
        assert!(p.set_began);
        assert_eq!(p.end, Working);
    }

    #[test]
    fn tool_after_needs_you_preserves_turn_beginning() {
        let steps = tool_plan(Tool::Start, false, &marks("", "", "needs_you", "1"), "1");
        assert_eq!(steps, []);
        let p = begin_plan("message", "tool", "needs_you", "1", "");
        assert_eq!((p.set_began, p.end), (false, Keep));
        // A later prompt in the same running turn keeps its beginning too.
        assert!(!plan("message", "prompt", "working").set_began);
    }

    #[test]
    fn promptless_tool_resumes_done_pane() {
        let steps = tool_plan(Tool::Start, false, &marks("", "", "done", ""), "");
        assert_eq!(steps, [BeginTurn]);
        assert_eq!(plan("message", "tool", "done").end, Working);
    }

    #[test]
    fn promptless_tool_establishes_beginning() {
        assert!(plan("message", "tool", "done").set_began);
        assert!(!begin_plan("message", "tool", "working", "1", "").set_began);
    }

    #[test]
    fn old_and_new_notice_header_preserves_attention() {
        for msg in [old_body("notice"), body("notice", TOKEN)] {
            assert_eq!(start(&msg), PromptKind::Notice);
            assert_eq!(plan("notice", "prompt", "needs_you").end, Keep);
        }
    }

    #[test]
    fn old_and_new_notice_end_preserves_attention() {
        let p = end_plan("needs_you", true, "");
        assert_eq!(
            (p.clear_perm, p.action, p.state),
            (false, "end", "needs_you")
        );
    }

    #[test]
    fn old_and_new_protocol_followed_by_user_text_clears_attention() {
        for msg in [old_body("notice"), body("notice", TOKEN)] {
            assert_eq!(start(&format!("{msg} user draft")), PromptKind::Local);
            assert_eq!(plan("local", "prompt", "needs_you").end, Working);
        }
    }

    #[test]
    fn codex_notice_turn_preserves_attention() {
        let payload = notify(&body("notice", TOKEN));
        assert_eq!(end_guard(&payload, TOKEN.as_bytes(), b""), proceed(false));
        assert_eq!(end_plan("needs_you", true, "").state, "needs_you");
        assert_eq!(plan("notice", "delivery", "needs_you").end, Keep);
    }

    #[test]
    fn codex_non_notice_delivery_clears_attention() {
        assert_eq!(plan("reply", "delivery", "needs_you").end, Working);
    }

    #[test]
    fn progress_reopens_done() {
        let p = plan("message", "progress", "done");
        assert_eq!(p.end, Working);
        assert!(!p.set_began);
    }

    #[test]
    fn old_and_new_notify_header_routes_receiver() {
        for msg in [old_body("notice"), body("notice", TOKEN)] {
            let n = notify_fields(&notify(&msg)).unwrap();
            assert_eq!(n.to, b"receiver");
            assert_eq!(n.thread, b"turn-test");
            assert_eq!(n.kind, b"agent-turn-complete");
            assert_eq!(n.user_input, b"0");
        }
    }

    #[test]
    fn old_and_new_notify_header_ends_turn() {
        for msg in [old_body("notice"), body("notice", TOKEN)] {
            assert_eq!(end_guard(&notify(&msg), b"", b""), proceed(false));
        }
    }

    #[test]
    fn wrapped_notice_preserves_attention() {
        let msg = body("notice", TOKEN);
        let wrapped =
            format!("<pasted_content id=\"wrapped\">{msg}</pasted_content id=\"wrapped\">");
        assert_eq!(start(&wrapped), PromptKind::Notice);
        let mismatched = format!("<pasted_content id=\"a\">{msg}</pasted_content id=\"b\">");
        assert_eq!(start(&mismatched), PromptKind::Local);
        assert_eq!(start(&format!("{wrapped} after")), PromptKind::Local);
    }

    #[test]
    fn claude_new_session_updates_stable_record() {
        let payload = object(&[
            ("prompt", s(&body("notice", TOKEN))),
            ("session_id", s(SESSION)),
        ]);
        assert_eq!(
            prompt_kind(&payload),
            Some((PromptKind::Notice, SESSION.into()))
        );
        assert_eq!(
            session("11111111-2222-4333-8444-555555555555"),
            "11111111-2222-4333-8444-555555555555"
        );
    }

    #[test]
    fn claude_invalid_session_is_ignored() {
        let suffixed = format!("{SESSION}suffix");
        let prefixed = format!("prefix{SESSION}");
        let multiline = "11111111-2222-4333-8444-555555555555\nid=bad";
        for invalid in ["", "not-a-uuid", &suffixed, &prefixed, multiline] {
            assert_eq!(session(invalid), "");
        }
    }

    #[test]
    fn claude_missing_session_retains_resume_id() {
        assert_eq!(
            prompt_kind(&object(&[("prompt", s("user"))])),
            Some((PromptKind::Local, String::new()))
        );
        let numeric = object(&[("session_id", Value::Number("1".into()))]);
        assert_eq!(prompt_kind(&numeric).unwrap().1, "");
    }

    #[test]
    fn notice_exposes_hook_attention() {
        assert_eq!(
            begin_plan("notice", "prompt", "working", "1", "1700000000").end,
            NeedsYou
        );
        assert_eq!(
            begin_plan("notice", "delivery", "needs_you", "", "1700000000").end,
            NeedsYou
        );
    }

    #[test]
    fn notice_end_preserves_permission_hook() {
        let p = end_plan("needs_you", true, "1700000000");
        assert_eq!(
            (p.clear_perm, p.action, p.state),
            (false, "end-attention", "needs_you")
        );
    }

    #[test]
    fn tool_start_resumes_permission_attention() {
        let steps = tool_plan(Tool::Start, false, &marks("17", "", "needs_you", "1"), "");
        assert_eq!(steps, [ClearPerm, SetWorking]);
    }

    #[test]
    fn perm_resumes_permission_attention() {
        assert!(perm_off_resumes("17", "needs_you", "", ""));
        assert!(!perm_off_resumes("", "needs_you", "", ""));
        assert!(!perm_off_resumes("17", "needs_you", "1", ""));
        assert!(!perm_off_resumes("17", "needs_you", "", "1"));
    }

    #[test]
    fn notice_retains_question_hook_provenance() {
        assert_eq!(start(&body("notice", TOKEN)), PromptKind::Notice);
        assert_eq!(plan("notice", "prompt", "needs_you").end, Keep);
    }

    #[test]
    fn question_answer_after_notice_resumes_work() {
        let steps = tool_plan(Tool::End, false, &marks("", "1", "needs_you", ""), "");
        assert_eq!(steps, [UnsetAsking, SetWorking]);
    }

    #[test]
    fn attention_survives_completed_turn() {
        assert_eq!(end_plan("needs_you", false, "").state, "needs_you");
    }

    #[test]
    fn top_level_notify_ends_idle() {
        let p = end_plan("working", false, "");
        assert_eq!((p.clear_perm, p.action, p.state), (true, "end", "idle"));
    }

    #[test]
    fn legacy_tokenless_delivery_can_finish() {
        let payload = notify("[request from sender to receiver via tmux-ask]");
        assert_eq!(end_guard(&payload, b"", b""), proceed(false));
        assert_eq!(notify_fields(&payload).unwrap().to, b"receiver");
    }

    #[test]
    fn prompt_turn_clears_stale_activity() {
        assert!(plan("local", "prompt", "idle").unset_activity);
    }

    #[test]
    fn tool_start_preserves_activity() {
        assert!(!plan("message", "tool", "working").unset_activity);
    }

    #[test]
    fn delivery_turn_clears_stale_activity() {
        assert!(plan("request", "delivery", "working").unset_activity);
    }

    #[test]
    fn progress_source_preserves_fresh_activity() {
        assert!(!plan("message", "progress", "working").unset_activity);
    }

    #[test]
    fn rebound_finishes_the_new_turn_and_discards_absent_prior_token() {
        let payload = notify("fresh direct user prompt after /new");
        assert_eq!(
            end_guard(&payload, TOKEN.as_bytes(), b"rebound"),
            proceed(true)
        );
        assert_eq!(notify_fields(&payload).unwrap().user_input, b"1");
    }

    #[test]
    fn same_thread_empty_token_end_still_finishes() {
        let payload = notify("second direct user prompt");
        assert_eq!(end_guard(&payload, b"", b""), proceed(false));
    }

    #[test]
    fn unchanged_thread_stale_guard_still_holds() {
        let payload = notify("does not contain newer request");
        assert_eq!(end_guard(&payload, TOKEN.as_bytes(), b""), EndGuard::Skip);
        // A substring of the token or a token outside a header never matches.
        let partial = notify(&body("request", "m123456789ab"));
        assert_eq!(end_guard(&partial, b"m123456789ab", b""), EndGuard::Skip);
        assert_eq!(
            end_guard(&notify(TOKEN), TOKEN.as_bytes(), b""),
            EndGuard::Skip
        );
    }

    #[test]
    fn matching_later_notify_finishes() {
        let payload = notify(&format!("noise {} more", body("request", TOKEN)));
        assert_eq!(end_guard(&payload, TOKEN.as_bytes(), b""), proceed(false));
    }

    #[test]
    fn rebound_retains_a_token_present_in_its_inputs() {
        let payload = notify(&body("request", TOKEN));
        assert_eq!(
            end_guard(&payload, TOKEN.as_bytes(), b"rebound"),
            proceed(false)
        );
    }

    #[test]
    fn rebound_without_input_array_finishes_and_drops_prior_token() {
        let payload = br#"{"type":"agent-turn-complete","thread-id":"missing-inputs-new","last-assistant-message":"done"}"#;
        assert_eq!(
            end_match(payload, TOKEN.as_bytes(), b"rebound"),
            EndMatch::Stale
        );
        assert_eq!(
            end_guard(payload, TOKEN.as_bytes(), b"rebound"),
            proceed(true)
        );
    }

    #[test]
    fn user_turn_start_clears_attention() {
        assert_eq!(start("use London"), PromptKind::Local);
        let p = plan("local", "prompt", "needs_you");
        assert_eq!(p.end, Working);
        assert!(p.unset_digest);
    }

    #[test]
    fn notice_turn_start_preserves_explicit_marker() {
        let p = plan("notice", "prompt", "needs_you");
        assert_eq!(p.end, Keep);
        assert!(!p.unset_digest);
    }

    #[test]
    fn new_request_resumes_work() {
        assert_eq!(plan("request", "delivery", "needs_you").end, Working);
    }

    #[test]
    fn codex_notify_preserves_explicit_attention() {
        assert_eq!(end_plan("needs_you", false, "").state, "needs_you");
    }

    /// needs-you.sh `tool`: Claude's compact hook JSON.
    fn tool_payload(name: &str) -> Vec<u8> {
        format!(r#"{{"session_id":"s","cwd":"/tmp/a \"q\"","hook_event_name":"PreToolUse","tool_name":"{name}","tool_input":{{"command":"echo \"tool_name\":\"AskUserQuestion\""}}}}"#).into_bytes()
    }

    #[test]
    fn permission_prompt_sets_the_overlay() {
        assert!(perm_on_applies(""));
    }

    #[test]
    fn next_tool_call_clears_permission() {
        let steps = tool_plan(Tool::Start, false, &marks("17", "", "working", "1"), "");
        assert_eq!(steps, [ClearPerm]);
    }

    #[test]
    fn failed_or_finished_tool_clears_permission() {
        let steps = tool_plan(Tool::End, false, &marks("17", "", "working", "1"), "");
        assert_eq!(steps, [ClearPerm]);
    }

    #[test]
    fn tool_call_with_nothing_to_clear_sets_no_question() {
        assert!(!asks_question(&tool_payload("Bash")));
        let steps = tool_plan(Tool::Start, false, &marks("", "", "working", "1"), "");
        assert_eq!(steps, []);
    }

    #[test]
    fn question_marks_its_own_attention() {
        assert!(asks_question(&tool_payload("AskUserQuestion")));
        let steps = tool_plan(Tool::Start, true, &marks("", "", "working", "1"), "");
        assert_eq!(steps, [MarkAsking, SetNeedsYou]);
    }

    #[test]
    fn question_permission_notification_sets_no_permission_overlay() {
        assert!(!perm_on_applies("1"));
    }

    #[test]
    fn answer_clears_question_markers() {
        let steps = tool_plan(Tool::End, false, &marks("", "1", "needs_you", "1"), "");
        assert_eq!(steps, [UnsetAsking, SetWorking]);
    }

    #[test]
    fn turn_start_clears_the_question_marker() {
        assert_eq!(plan("local", "prompt", "needs_you").end, Working);
    }

    #[test]
    fn answer_keeps_explicit_attention() {
        let held = marks("", "", "needs_you", "1");
        assert_eq!(tool_plan(Tool::Start, true, &held, "1"), []);
        assert_eq!(tool_plan(Tool::End, false, &held, "1"), []);
    }

    #[test]
    fn question_result_preserves_newer_explicit_attention() {
        let steps = tool_plan(Tool::End, false, &marks("", "1", "needs_you", "1"), "1");
        assert_eq!(steps, [UnsetAsking]);
    }

    #[test]
    fn elicitation_dialog_needs_the_user() {
        let steps = tool_plan(Tool::Ask, false, &marks("", "", "working", "1"), "");
        assert_eq!(steps, [MarkAsking, SetNeedsYou]);
    }

    #[test]
    fn repeated_elicitation_notice_keeps_one_question() {
        assert_eq!(
            tool_plan(Tool::Ask, false, &marks("", "1", "needs_you", "1"), ""),
            []
        );
    }

    #[test]
    fn next_tool_call_clears_an_elicitation() {
        let steps = tool_plan(Tool::Start, false, &marks("", "1", "needs_you", ""), "");
        assert_eq!(steps, [BeginTurn, UnsetAsking, SetWorking]);
    }

    #[test]
    fn elicitation_answer_keeps_explicit_attention() {
        let steps = tool_plan(Tool::End, false, &marks("", "1", "needs_you", "1"), "1");
        assert_eq!(steps, [UnsetAsking]);
    }

    #[test]
    fn elicitation_result_also_clears_permission() {
        let steps = tool_plan(Tool::End, false, &marks("17", "", "needs_you", "1"), "1");
        assert_eq!(steps, [ClearPerm]);
    }

    #[test]
    fn stopfailure_turn_end_clears_permission() {
        let p = end_plan("working", true, "17");
        assert!(p.clear_perm);
        assert_eq!(p.state, "done");
    }

    #[test]
    fn request_does_not_start_untracked_receiver() {
        assert!(!delivery_starts("", "codex"));
        assert!(!delivery_starts("0", "codex"));
    }

    #[test]
    fn shell_panes_skip_turn_events() {
        assert!(!event_applies("1"));
        assert!(event_applies(""));
    }

    #[test]
    fn first_codex_notify_enables_tracking() {
        let payload = br#"{"type":"agent-turn-complete","thread-id":"tracking-thread","input-messages":["[request from boss to legacy via tmux-ask] task"],"last-assistant-message":"done"}"#;
        let n = notify_fields(payload).unwrap();
        assert_eq!(
            (n.thread.as_slice(), n.to.as_slice()),
            (&b"tracking-thread"[..], &b"legacy"[..])
        );
    }

    #[test]
    fn plain_codex_first_notify_binds_stable_identity() {
        let plain = br#"{"type":"agent-turn-complete","thread-id":"plain-thread","input-messages":["hello"],"last-assistant-message":"hello back"}"#;
        let n = notify_fields(plain).unwrap();
        assert_eq!(n.to, b"");
        assert_eq!(n.user_input, b"1");
        assert_eq!(n.last_words, b"hello back");
        assert_eq!(end_plan("working", false, "").state, "idle");
        // A title side thread stays inert.
        let side = br#"{"type":"agent-turn-complete","thread-id":"side-thread","last-assistant-message":"{\"title\":\"Title\"}"}"#;
        assert_eq!(notify_fields(side).unwrap().kind, b"title");
        let two =
            br#"{"type":"agent-turn-complete","last-assistant-message":" {\"title\":1,\"x\":2}"}"#;
        assert_eq!(notify_fields(two).unwrap().kind, b"agent-turn-complete");
    }

    #[test]
    fn manual_new_logs_old_binding_and_normal_context() {
        let payload = br#"{"type":"agent-turn-complete","thread-id":"t","last-assistant-message":"  done\n\t now  "}"#;
        let n = notify_fields(payload).unwrap();
        assert_eq!(n.last_words, b" done now ");
        assert_eq!(n.to, b"");
        assert_eq!(n.user_input, b"0");
        let long = "x".repeat(90);
        let payload = object(&[("last-assistant-message", s(&long))]);
        assert_eq!(notify_fields(&payload).unwrap().last_words.len(), 80);
    }

    #[test]
    fn local_completion_returns_idle() {
        assert_eq!(end_plan("working", false, "").state, "idle");
    }

    #[test]
    fn perl_failures_and_bytes() {
        assert_eq!(prompt_kind(b"[]"), None);
        assert_eq!(prompt_kind(b"true"), None);
        assert_eq!(
            prompt_kind(b"not json"),
            Some((PromptKind::Local, String::new()))
        );
        assert_eq!(notify_output(b"[1]"), None);
        assert_eq!(end_match(b"[]", b"m1", b""), EndMatch::Failed);
        assert_eq!(end_guard(b"[]", b"m1", b""), proceed(false));
        let latin = object(&[("last-assistant-message", s("caf\u{e9}"))]);
        assert!(notify_output(&latin).unwrap().ends_with(b"caf\xe9\x1f0"));
        let wide = object(&[("last-assistant-message", s("caf\u{e9}\u{2603}"))]);
        assert!(notify_output(&wide)
            .unwrap()
            .ends_with("caf\u{e9}\u{2603}\x1f0".as_bytes()));
    }

    #[test]
    fn bash_read_fields() {
        let f = |line: &[u8]| read_fields(line, 0x1f, 3);
        assert_eq!(f(b"x\x1fy\x1fz\x1f"), [&b"x"[..], b"y", b"z"]);
        assert_eq!(f(b"x\x1fy\x1fz\x1fw"), [&b"x"[..], b"y", b"z\x1fw"]);
        assert_eq!(f(b"x\x1fy\x1fz\x1f\x1f"), [&b"x"[..], b"y", b"z\x1f\x1f"]);
        assert_eq!(f(b"x\x1f\x1fz\nmore"), [&b"x"[..], b"", b"z"]);
        assert_eq!(f(b"x\x1fy\x1f\x1f"), [&b"x"[..], b"y", b""]);
        assert_eq!(f(b"x\0y"), [&b"xy"[..], b"", b""]);
        let m = Marks::parse(b"|1|needs_you|1|");
        assert_eq!(
            (m.asking, m.state, m.turn_began),
            (b"1".to_vec(), b"needs_you".to_vec(), Vec::new())
        );
    }

    #[test]
    fn complete_messages_only() {
        let two = format!("{}\n\n{}", body("notice", TOKEN), body("reply", TOKEN));
        assert_eq!(start(&two), PromptKind::Message);
        let crlf = body("notice", TOKEN).replacen('\n', "\r\n", 1);
        assert_eq!(start(&crlf), PromptKind::Notice);
        let unterminated = "[notice from a to b via tmux-ask]\nbody";
        assert_eq!(start(unterminated), PromptKind::Local);
        let mismatched = "[notice from a to b via tmux-ask]\nbody\n[end of notice from a to c]";
        assert_eq!(start(mismatched), PromptKind::Local);
        let bad_token = body("notice", "m123456789ABC");
        assert_eq!(start(&bad_token), PromptKind::Local);
        assert_eq!(start("   "), PromptKind::Local);
    }
}
