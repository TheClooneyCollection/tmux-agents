# Mission tags on plain messages

Approved in M71 on 2026-12-03.

`tmux-ask --mission ID` previously rejected plain requests, costing agents a failed turn and leaving requests out of mission history. Accept it and use the same `[ID title]` label as `mission send`, preserving an existing label for that exact ID. Append the message as existing `progress` log data; unknown IDs fail before publication.

Replies and notices use the same rule for consistency. Notes and retained summaries keep their existing progress/report behaviour. This avoids a new log kind and removes the requirement to manually label ordinary requests.
