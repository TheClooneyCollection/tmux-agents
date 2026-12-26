#!/usr/bin/env bash
# Run the board and mission protocol client on the shared private cat fixture.
set -euo pipefail
exec /bin/bash "$(dirname "$0")/agents-mcp.sh" agents_mcp_tools
