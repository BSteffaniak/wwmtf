#!/usr/bin/env bash
set -euo pipefail

# Shared hyperchad.dev phases this stack manages, each adopted or guarded
# before planning.
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# Reviewed baseline: the planning-poker redirects that predate this stack.
"$SCRIPT_DIR/adopt-cloudflare-ruleset.sh" \
    http_request_dynamic_redirect \
    'cloudflare_ruleset.redirects[0]' \
    67478f03550248edb045997f49ded3ce \
    aa31e6fbfd7fc431db2be98c92b02279dc35346aaaec108cf4b87acf194404a2

"$SCRIPT_DIR/adopt-cloudflare-ruleset.sh" \
    http_response_compression \
    'cloudflare_ruleset.compression[0]'
