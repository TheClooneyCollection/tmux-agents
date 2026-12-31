//! The picker listing over a fake world, transcribed from list-scope,
//! list-ids, member-ui and command-ui.
use super::*;
use ta_testkit::ListWorld;

const ROWS: &[u8] = b"H\x1e%1\x1fworker-2\x1fworker\x1e%2\x1fworker\x1fother\x1e\n\n";

#[test]
fn returns_to_exact_full_name_after_header() {
    assert_eq!(
        position(
            b"H\x1e%1\x1fworker-2\x1fworker\x1e%2\x1fworker\x1fother\x1e",
            b"worker"
        ),
        "2\n"
    );
    assert_eq!(position(b"H\x1e%1 worker-2 info\x1e", b"worker"), "");
    assert_eq!(position(b"H\x1e%1\nworker info\x1e", b"worker"), "1\n");
}

#[test]
fn the_prompt_picks_mode_and_scope() {
    for (prompt, rows) in [
        ("", "rows sub window "),
        ("agents · this window> ", "rows sub window "),
        ("all · this window> ", "rows all window "),
        ("agents · all windows> ", "rows sub all "),
        ("all · all windows> ", "rows all all "),
    ] {
        let mut w = ListWorld::default();
        w.set("FZF_PROMPT", prompt);
        assert!(matches!(list(&mut w, false), Ok(Some(_))));
        assert_eq!(w.log, ["ids", rows], "{prompt:?}");
    }
    let mut w = ListWorld::default();
    w.set("TMUX_AGENTS_LIST_CLIENT", "client-1");
    list(&mut w, false).unwrap();
    assert_eq!(w.log[1], "rows sub window client-1");
}

#[test]
fn render_selections_decline_to_the_pipeline() {
    for (key, value) in [
        ("BOARD_HINT", "x"),
        ("LIST_PREVIEW", "1"),
        ("LIST_BOARD", "1"),
        ("LIST_CHIP", "1"),
    ] {
        let mut w = ListWorld::default();
        w.set(key, value);
        assert!(matches!(list(&mut w, false), Ok(None)), "{key}");
        assert!(w.log.is_empty() && w.out.is_empty());
    }
    let mut w = ListWorld::default();
    w.set("LIST_CHIP", "0");
    assert!(matches!(list(&mut w, false), Ok(Some(_))), "only 1 selects");
}

#[test]
fn rows_print_nul_separated() {
    let mut w = ListWorld {
        rows: ROWS.to_vec(),
        ..ListWorld::default()
    };
    list(&mut w, false).unwrap();
    assert_eq!(
        w.out,
        b"H\0%1\x1fworker-2\x1fworker\0%2\x1fworker\x1fother\0\n\n"
    );
}

#[test]
fn the_first_listing_records_the_selected_row() {
    let mut w = ListWorld {
        rows: ROWS.to_vec(),
        ..ListWorld::default()
    };
    w.set("TMUX_AGENTS_SELECT_FILE", "/sel");
    w.set("TMUX_AGENTS_SELECT", "worker");
    w.in_tmux = false;
    assert!(
        matches!(list(&mut w, true), Ok(Some(c)) if c == ExitCode::SUCCESS),
        "no tmux check"
    );
    assert_eq!(w.log[2], "write /sel \"2\\n\"");
    assert_eq!(
        w.out, b"H\0%1\x1fworker-2\x1fworker\0%2\x1fworker\x1fother\0",
        "trailing newlines go"
    );
    let mut w = ListWorld {
        rows: ROWS.to_vec(),
        ..ListWorld::default()
    };
    w.set("TMUX_AGENTS_SELECT_FILE", "/sel");
    list(&mut w, true).unwrap();
    assert_eq!(w.log[2], "write /sel \"\"", "no selection empties the file");
    let mut w = ListWorld {
        writable: false,
        ..ListWorld::default()
    };
    w.set("TMUX_AGENTS_SELECT_FILE", "/sel");
    assert!(matches!(list(&mut w, true), Err(Error::Fail)));
    assert!(w.out.is_empty());
}

#[test]
fn a_failed_build_keeps_its_code_and_hides_first_rows() {
    let mut w = ListWorld {
        rows: b"partial".to_vec(),
        built: false,
        ..ListWorld::default()
    };
    w.set("TMUX_AGENTS_SELECT_FILE", "/sel");
    assert!(matches!(list(&mut w, true), Ok(Some(c)) if c == ExitCode::FAILURE));
    assert!(w.out.is_empty() && !w.log.iter().any(|l| l.starts_with("write")));
    let mut w = ListWorld {
        rows: b"partial".to_vec(),
        built: false,
        ..ListWorld::default()
    };
    assert!(matches!(list(&mut w, false), Ok(Some(c)) if c == ExitCode::FAILURE));
    assert_eq!(w.out, b"partial", "a reload still shows what it has");
}

#[test]
fn reloads_need_tmux_and_agent_ids() {
    let mut w = ListWorld {
        in_tmux: false,
        ..ListWorld::default()
    };
    assert!(matches!(list(&mut w, false), Err(Error::Die(_))));
    assert!(w.log.is_empty());
    let mut w = ListWorld {
        ids_ok: false,
        ..ListWorld::default()
    };
    assert!(matches!(list(&mut w, false), Err(Error::Fail)));
    assert_eq!(w.log, ["ids"]);
}

#[test]
fn toggles_flip_one_dimension_and_reload() {
    let mut w = ListWorld::default();
    toggle(&mut w, View::parse("agents · this window> "), true).unwrap();
    assert_eq!(w.log, ["tmux set-option -g @tmux_agents_list_mode all"]);
    let reload = "change-prompt(all · this window> )+reload('/bin/tmux-agents' --list)\n";
    assert_eq!(String::from_utf8(w.out).unwrap(), reload);
    let mut w = ListWorld::default();
    toggle(&mut w, View::parse("all · this window> "), false).unwrap();
    assert!(w.log.is_empty(), "scope is not remembered");
    let reload = "change-prompt(all · all windows> )+reload('/bin/tmux-agents' --list)\n";
    assert_eq!(String::from_utf8(w.out).unwrap(), reload);
}
