# Claim gates by task ID

Pooled workers take the next ready task automatically. A gate can be ready before the person coordinating it wants it claimed.

Reserve titles starting with the exact prefix `Gate:` for explicit claims. Exclude gates from both counts when automatic selection fails. Counting them as blocked would misrepresent ready gates. Keep dependency and holder checks for explicit claims.
