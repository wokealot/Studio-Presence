#!/usr/bin/env bash
# End-to-end test on Linux: real plugin Luau code -> real companion -> mock Discord.
# Needs: cargo, python3. Builds the companion (headless on non-Windows) and the harness.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="$(mktemp -d)"
PORT=47900
trap 'kill $(jobs -p) 2>/dev/null || true; rm -rf "$WORK"' EXIT

mkdir -p "$WORK/config/StudioPresence" "$WORK/runtime"
echo '{"schema":1,"setup_complete":true,"enabled":true,"general":{"port":'$PORT'}}' > "$WORK/config/StudioPresence/config.json"

python3 "$ROOT/scripts/mock_discord.py" "$WORK/runtime/discord-ipc-0" > "$WORK/discord.log" &
(cd "$ROOT/desktop" && cargo build -q)
(cd "$ROOT/tools/plugin-harness" && cargo build -q)

# Fast, deterministic regressions before the live companion scenario.
"$ROOT/tools/plugin-harness/target/debug/plugin-harness" "$ROOT/plugin/src" "$ROOT/tools/plugin-harness/compatibility.luau" "$PORT" 000000

APPDATA= LOCALAPPDATA= XDG_CONFIG_HOME="$WORK/config" XDG_DATA_HOME="$WORK/data" XDG_RUNTIME_DIR="$WORK/runtime" \
  "$ROOT/desktop/target/debug/StudioPresence" --pair > "$WORK/app.log" 2>&1 &
for _ in $(seq 50); do grep -q "pairing code" "$WORK/app.log" && break; sleep 0.1; done
CODE="$(grep -o 'pairing code: [0-9]*' "$WORK/app.log" | awk '{print $3}')"

"$ROOT/tools/plugin-harness/target/debug/plugin-harness" "$ROOT/plugin/src" "$ROOT/tools/plugin-harness/scenario.luau" "$PORT" "$CODE" | tee "$WORK/harness.log"
sleep 22

echo "--- checks on what reached the app and Discord"
fail=0
check() { if eval "$2"; then echo "ok - $1"; else echo "FAIL - $1"; fail=1; fi; }
privacy_bodies="$(sed -n '/MARK privacy-on/,/MARK privacy-off/p' "$WORK/harness.log" | grep 'session/activity' || true)"
check "activity sent while privacy mode was on carried no names" '! grep -q "CombatService" <<<"$privacy_bodies"'
check "no request ever carried source code" '! grep -q "local Line" "$WORK/harness.log"'
check "Discord showed the editing presence" 'grep -q "Working on CombatService.luau" "$WORK/discord.log"'
check "Discord showed the cursor as line:column" 'grep -q "CombatService.luau:148:24" "$WORK/discord.log"'
check "unicode column counted characters, not bytes" 'grep -q "\"state\": \"Working on CombatService.luau:10:10" "$WORK/discord.log"'
check "Discord showed a private presence while privacy mode was on" 'grep -q "\"Working on a private project\"\|\"Working in Studio\"" "$WORK/discord.log"'
check "the presence was cleared when the plugin unloaded" 'tail -n 3 "$WORK/discord.log" | grep -q "cleared"'
echo "--- Discord received $(grep -c '^activity' "$WORK/discord.log") updates"
cat "$WORK/discord.log"
exit $fail
