# Four CI suite shards

The offline suites ran serially for about 17 minutes on macOS and 11 minutes on Ubuntu. The spawn naming suite alone took 170 seconds on macOS.

The user chose four independent runner shards per OS and two smaller spawn naming suites, retaining every assertion. Use a committed longest-first greedy assignment based on measured macOS times. Unlisted suites run in shard 0 with a warning. Local runs without a selector still execute every suite.

Separate runners avoid adding CPU contention and timing flakiness within a job. Three shards leave a longer critical path; parallel suite processes on one runner were rejected for contention risk.
