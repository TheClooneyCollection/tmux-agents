"""Message planning before identity locks, and rendering at publication."""
from __future__ import annotations

import os
import sys


def message_id(candidate: str = '') -> str:
    if len(candidate) == 13 and candidate.startswith('m') and not candidate[1:].strip('0123456789abcdef'):
        return candidate
    return 'm' + os.urandom(6).hex()


def parse_ask(args: list[str]) -> list[str]:
    """Return a fixed sequence of data fields for Bash, never shell source."""
    values: dict[str, str] = {}
    flags: set[str] = set()
    target = ''
    needs = {'--request-id': 'an ID', '--mission': 'an ID', '--summary': 'text',
             '--message-file': 'a path', '--from': 'a name'}
    i = 0
    while i < len(args):
        arg = args[i]
        i += 1
        if arg in ('-h', '--help'):
            return ['help']
        if arg == '--':
            break
        if arg in needs:
            if arg == '--from' and i == len(args):
                return ['error']
            if i == len(args) or (not args[i] and arg in ('--summary', '--mission')):
                raise ValueError(f'{arg} needs {needs[arg]}')
            if arg in ('--summary', '--message-file') and arg in values:
                raise ValueError(f'{arg} may only be used once')
            if arg == '--request-id':
                print('tmux-ask: --request-id is no longer needed', file=sys.stderr)
            values[arg] = args[i]
            i += 1
        elif arg in ('--reply', '--notice', '--note', '--any'):
            flags.add(arg)
        elif arg.startswith('-'):
            return ['usage']
        elif not target:
            target = arg
        else:
            i -= 1
            break
    if not target and '--reply' not in flags:
        return ['usage']
    if '--note' in flags and flags.intersection(('--reply', '--notice')):
        raise ValueError('--note conflicts with --reply and --notice')
    positional = i < len(args)
    file = '--message-file' in values
    summary = values.get('--summary', '')
    if summary and file and positional:
        raise ValueError('--summary with --message-file cannot also take positional text')
    kind = next((k for k in ('note', 'notice', 'reply') if '--' + k in flags), 'request')
    log = {'request': 'request', 'reply': 'report', 'notice': 'note', 'note': 'note'}[kind]
    token = message_id(os.getenv('TMUX_ASK_MCP_ID', ''))
    retain = bool(summary or (file and positional))
    pointer = f'\nRead the full message here: tmux-read {token}' if retain else ''
    return ['send', target, values.get('--from', ''), values.get('--mission', ''), kind, log,
            str(int('--reply' in flags)), str(int('--any' in flags)), str(int(file)),
            values.get('--message-file', ''), summary, str(int(positional)), ' '.join(args[i:]),
            token, pointer]


def message_body(text: bytes, kind: str, sender: str, receiver: str, token: str,
                 flags: str = '', adapter: str = '') -> bytes:
    label = f'{kind} from {sender} to {receiver}'
    if kind == 'notice':
        footer = 'This is a notice. No reply or action is needed; carry on with what you were doing.'
    elif kind == 'reply':
        footer = 'This is a reply. Do not answer it unless you have a new request.'
    elif kind == 'request':
        extra = ' ' + flags if flags else ''
        command = f'tmux-ask --from {receiver}{extra} --reply {sender}'
        if adapter == 'claude':
            reply = f"reply with:\n{command} <<'MSG'\n<your reply>\nMSG"
        else:
            reply = (f'send a reply as one quoted argument (multi-line text is allowed): {command} "answer". '
                     f'For a long report, use --reply {sender} --summary "short summary" -- "full report" '
                     'to retain the body and send only the summary plus a tmux-read pointer.')
        footer = f'You are {receiver}. When done, {reply}'
    else:
        raise ValueError('quiet notes have no paste body')
    return (os.fsencode(f'[{label} via tmux-ask · {token or message_id()}]\n') + text
            + os.fsencode(f'\n\n({footer})\n[end of {label}]'))


if __name__ == '__main__':
    try:
        fields = parse_ask(sys.argv[1:])
    except ValueError as error:
        sys.exit(f'tmux-ask: {error}')
    sys.stdout.buffer.write(os.fsencode('\0'.join(fields) + '\0'))
