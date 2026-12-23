#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TEST_DIR="$(mktemp -d)"
trap 'rm -rf "$TEST_DIR"' EXIT

mkdir -p "$TEST_DIR/bin" "$TEST_DIR/repo/scripts" "$TEST_DIR/repo/infra/deploy"
cp "$ROOT_DIR/scripts/adopt-cloudflare-ruleset.sh" "$ROOT_DIR/scripts/adopt-cloudflare-rulesets.sh" "$TEST_DIR/repo/scripts/"

cat >"$TEST_DIR/bin/curl" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
output=
url=
while (($#)); do
    case "$1" in
        --output)
            output="$2"
            shift 2
            ;;
        --write-out|--header)
            shift 2
            ;;
        --silent|--show-error)
            shift
            ;;
        *)
            url="$1"
            shift
            ;;
    esac
done
case "$url" in
    *'/zones?'*)
        printf '%s\n' '{"success":true,"result":[{"id":"zone-id"}]}' >"$output"
        printf '200'
        ;;
    *'/entrypoint')
        case "${MOCK_RULESET_SCENARIO:?}" in
            missing)
                printf '%s\n' '{"success":false,"errors":[{"message":"not found"}]}' >"$output"
                printf '404'
                ;;
            empty)
                printf '%s\n' '{"success":true,"result":{"id":"ruleset-id","rules":[]}}' >"$output"
                printf '200'
                ;;
            populated)
                printf '%s\n' '{"success":true,"result":{"id":"67478f03550248edb045997f49ded3ce","rules":[{"action":"redirect","action_parameters":{"from_value":{"status_code":301,"target_url":{"expression":"concat(\"https://planning-poker-assets-test.hyperchad.dev\", http.request.uri.path)"}}},"description":"Redirect /public/* to R2 bucket","enabled":true,"expression":"starts_with(http.request.uri.path, \"/public/\") and http.host eq \"planning-poker-test.hyperchad.dev\"","id":"a3f6cac78a954cee93f71404089dd956","last_updated":"2025-08-01T15:38:01.440631Z","ref":"redirect_public_to_r2","version":"1"},{"action":"redirect","action_parameters":{"from_value":{"status_code":301,"target_url":{"expression":"concat(\"https://planning-poker-assets-test.hyperchad.dev\", http.request.uri.path)"}}},"description":"Redirect /js/* to R2 bucket","enabled":true,"expression":"starts_with(http.request.uri.path, \"/js/\") and http.host eq \"planning-poker-test.hyperchad.dev\"","id":"ca8ad7f42b3e4043873ff3db6bc350da","last_updated":"2025-08-01T15:38:01.440631Z","ref":"redirect_js_to_r2","version":"1"},{"action":"redirect","action_parameters":{"from_value":{"status_code":301,"target_url":{"value":"https://planning-poker-assets-test.hyperchad.dev/favicon.ico"}}},"description":"Redirect favicon.ico to R2 bucket","enabled":true,"expression":"http.request.uri.path eq \"/favicon.ico\" and http.host eq \"planning-poker-test.hyperchad.dev\"","id":"45ff74f697534c1693f257f25855fc11","last_updated":"2025-08-01T15:38:01.440631Z","ref":"redirect_favicon_to_r2","version":"1"},{"action":"redirect","action_parameters":{"from_value":{"preserve_query_string":true,"status_code":301,"target_url":{"expression":"concat(\"https://wwmtf.hyperchad.dev\", substring(http.request.uri.path, 12))"}}},"description":"Redirect /games/wwmtf to the canonical application hostname","enabled":true,"expression":"http.host eq \"hyperchad.dev\" and (http.request.uri.path eq \"/games/wwmtf\" or starts_with(http.request.uri.path, \"/games/wwmtf/\"))","id":"f8100e0d5dc34c589c7d6a4c16cde2a0","last_updated":"2026-08-03T03:08:24.204525Z","ref":"wwmtf_path_redirect","version":"1"}]}}' >"$output"
                printf '200'
                ;;
            unknown)
                printf '%s\n' '{"success":true,"result":{"id":"unknown-ruleset","rules":[{"ref":"unknown_redirect","description":"Unknown redirect"}]}}' >"$output"
                printf '200'
                ;;
        esac
        ;;
    *)
        echo "unexpected URL: $url" >&2
        exit 1
        ;;
esac
EOF
chmod +x "$TEST_DIR/bin/curl"

cat >"$TEST_DIR/bin/tofu" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
case "$*" in
    "-chdir=infra/deploy state list")
        if [[ "${MOCK_RULESET_SCENARIO:?}" == "managed" ]]; then
            printf '%s\n' 'cloudflare_ruleset.redirects[0]' 'cloudflare_ruleset.compression[0]'
        else
            exit 1
        fi
        ;;
    "-chdir=infra/deploy import -input=false cloudflare_ruleset.redirects[0] zones/zone-id/ruleset-id"|\
    "-chdir=infra/deploy import -input=false cloudflare_ruleset.redirects[0] zones/zone-id/67478f03550248edb045997f49ded3ce")
        printf 'imported\n' >>"${MOCK_IMPORT_LOG:?}"
        ;;
    "-chdir=infra/deploy import -input=false cloudflare_ruleset.compression[0] zones/zone-id/ruleset-id")
        printf 'imported compression\n' >>"${MOCK_IMPORT_LOG:?}"
        ;;
    *)
        echo "unexpected tofu arguments: $*" >&2
        exit 1
        ;;
esac
EOF
chmod +x "$TEST_DIR/bin/tofu"

run_scenario() {
    local scenario="$1"
    shift
    (
        cd "$TEST_DIR/repo"
        PATH="$TEST_DIR/bin:$PATH" \
            MOCK_RULESET_SCENARIO="$scenario" \
            MOCK_IMPORT_LOG="$TEST_DIR/imports" \
            CLOUDFLARE_API_TOKEN=cloudflare-token \
            CLOUDFLARE_ACCOUNT_ID=account-id \
            "$@"
    )
}

redirects() {
    run_scenario "$1" ./scripts/adopt-cloudflare-ruleset.sh \
        http_request_dynamic_redirect 'cloudflare_ruleset.redirects[0]' \
        67478f03550248edb045997f49ded3ce \
        aa31e6fbfd7fc431db2be98c92b02279dc35346aaaec108cf4b87acf194404a2
}

compression() {
    run_scenario "$1" ./scripts/adopt-cloudflare-ruleset.sh \
        http_response_compression 'cloudflare_ruleset.compression[0]'
}

: >"$TEST_DIR/imports"
redirects missing
[[ ! -s "$TEST_DIR/imports" ]]

redirects empty
grep -Fxq imported "$TEST_DIR/imports"

redirects populated
[[ "$(grep -c '^imported$' "$TEST_DIR/imports")" -eq 2 ]]

if redirects unknown; then
    echo "Unknown unmanaged ruleset was not rejected" >&2
    exit 1
fi

: >"$TEST_DIR/imports"
compression missing
[[ ! -s "$TEST_DIR/imports" ]]

compression empty
grep -Fxq 'imported compression' "$TEST_DIR/imports"

# Without a reviewed baseline, any existing rules are refused, even ones that
# happen to match another phase's baseline.
for scenario in populated unknown; do
    if compression "$scenario"; then
        echo "Unreviewed ${scenario} compression ruleset was not rejected" >&2
        exit 1
    fi
done

# The wrapper's arguments reach the script, and managed phases are left alone.
: >"$TEST_DIR/imports"
run_scenario managed ./scripts/adopt-cloudflare-rulesets.sh
[[ ! -s "$TEST_DIR/imports" ]]

if run_scenario managed ./scripts/adopt-cloudflare-ruleset.sh only-one-argument; then
    echo "Missing arguments were not rejected" >&2
    exit 1
fi

echo "Cloudflare ruleset adoption tests passed"
