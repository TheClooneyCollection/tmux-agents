#!/bin/sh
exec "${TMUX_AGENTS_RS:-${0%/*}/tmux-agents-rs}" notes-digest "$@"
