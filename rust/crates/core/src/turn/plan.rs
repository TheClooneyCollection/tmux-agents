//! Turn begin and end plans and the tool and permission hook steps.

use super::read_fields;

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
