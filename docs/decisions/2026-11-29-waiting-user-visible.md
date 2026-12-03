# Keep user waits visible

A designer ended a turn with a question in plain text. Its done row folded into a count, hiding the request for user input.

Only when you have asked the user a question or need their decision, explicitly report `--needs-you` with a short question. Awaiting new work stays idle. Claude question hooks already set attention; Codex question tools need the report. Turn end preserves explicit attention.

In a non-done mission whose attached agents are all done, keep the most recently active agent visible with its activity and fold the rest. Use the state-change timestamp, with snapshot order breaking ties. Apply the same selection to terminal and web through JSON. Missions with any non-done agent, completed missions, running-view filtering and the show-done toggle keep their existing behavior.

Folding every row was rejected because an unfinished mission must retain a readable last report even when an agent forgets to mark its question.
