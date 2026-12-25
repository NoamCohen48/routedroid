#!/usr/bin/env bash
# `routedroid connect` and `disconnect`, as a script or agent uses them,
# against a real app: connect returns with the phone on the LAN, is safe to
# repeat, and disconnect takes it off again. The helper runs as in userns.sh.
#
#   connect.sh [SERIAL]
#
# Needs what userns.sh needs, and python3.
set -u -o pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
# shellcheck source-path=SCRIPTDIR source=../lib.sh
source "$HERE/../lib.sh"
SERIAL=${1:-emulator-5554}
H=$HERE/../../host/target/release
rig_tmp connect
PHONE_IP=10.90.0.7; HOST_IP=10.90.0.1
"$HERE/prepare-device.sh" "$SERIAL"

userns_start || exit 1
in_ns ip link add lan0 type dummy
in_ns ip addr add $HOST_IP/24 dev lan0
in_ns ip link set lan0 up
printf '[[interface]]\nname = "lan0"\nphone_addresses = ["%s/32"]\n' $PHONE_IP > "$S/helper.toml"
in_ns "$H/routedroid-helper" --state-dir "$S/state" --policy "$S/helper.toml" serve --socket "$S/helper.sock" > "$S/helper.log" 2>&1 &
HPID=$!
wait_for_socket "$S/helper.sock"
XDG_CONFIG_HOME="$S/config" "$H/routedroidd" --notify false --socket "$S/control.sock" --helper-socket "$S/helper.sock" > "$S/daemon.log" 2>&1 &
DPID=$!
wait_for_socket "$S/control.sock"
cleanup() { kill "$DPID" 2>/dev/null; wait "$DPID" 2>/dev/null; kill "$HPID" 2>/dev/null; kill "$NSPID" 2>/dev/null; }
trap cleanup EXIT

rd() { env -u ANDROID_SERIAL "$H/routedroid" --socket "$S/control.sock" --json "$@"; }
# json FILE EXPRESSION: true if it holds of the document `d`.
json() { python3 -I -c 'import json,sys; d=json.load(open(sys.argv[1])); sys.exit(not eval(sys.argv[2]))' "$1" "$2"; }

# An emulator reached over TCP (host:port serial) needs saying so.
NET=(); [[ $SERIAL == *:* ]] && NET=(--allow-network-adb)

rd connect "$SERIAL" "${NET[@]}" --lan-if lan0 --phone-ip $PHONE_IP --no-dns > "$S/connect.json" 2> "$S/connect.err"
check "connect exit 0" [ $? -eq 0 ]
check "connect: on the LAN" json "$S/connect.json" "len(d)==1 and d[0]['ok'] and d[0]['state']=='active' and d[0]['phone_ip']=='$PHONE_IP'"
check "ping PC -> phone" in_ns ping -c 3 -W 2 $PHONE_IP

rd connect "$SERIAL" > "$S/again.json" 2>&1
check "connect again exit 0" [ $? -eq 0 ]
check "connect again: already connected" json "$S/again.json" "d[0]['ok'] and d[0]['already_connected']"
rd connect --all > "$S/all.json" 2>&1
check "connect --all includes it" json "$S/all.json" "[p['serial'] for p in d]==['$SERIAL'] and d[0]['ok']"
rd status "$SERIAL" > "$S/status.json"
check "status of one phone" json "$S/status.json" "len(d)==1 and d[0]['serial']=='$SERIAL'"

rd disconnect --all > "$S/disconnect.json" 2>&1
check "disconnect exit 0" [ $? -eq 0 ]
check "disconnect: stopped" json "$S/disconnect.json" "d[0]['serial']=='$SERIAL' and d[0]['result']=='clean'"
rd status > "$S/after.json"
check "nothing connected" json "$S/after.json" "d==[]"
rd disconnect "$SERIAL" > "$S/twice.json" 2>&1
check "disconnect again exit 2" [ $? -eq 2 ]
check "disconnect again: says why" json "$S/twice.json" "d[0]['error']['kind']=='usage'"
check "TUN gone" eval '! in_ns ip link show phone0 >/dev/null 2>&1'
rig_end
