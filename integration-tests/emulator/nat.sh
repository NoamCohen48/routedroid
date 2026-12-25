#!/usr/bin/env bash
# A NAT connection end to end, against a real app: the phone reaches hosts
# behind two different interfaces of the "PC", which know nothing of the NAT
# subnet. The helper runs as in userns.sh.
#
#   nat.sh [SERIAL]
#
# Needs what userns.sh needs, and python3.
set -u -o pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
# shellcheck source-path=SCRIPTDIR source=../lib.sh
source "$HERE/../lib.sh"
SERIAL=${1:-emulator-5554}
H=$HERE/../../host/target/release
rig_tmp nat
"$HERE/prepare-device.sh" "$SERIAL"

userns_start || exit 1
in_ns sysctl -qw net.ipv4.ip_forward=0
# beyond IF N FAR: a namespace behind IF (192.168.N.0/24) that answers for FAR.
peers=()
beyond() {
    "${NS[@]}" unshare -n sleep infinity & local pid=$!
    peers+=("$pid")
    local far=(nsenter -t "$pid" -U -n --preserve-credentials) _
    for _ in $(seq 1 100); do
        [[ $(readlink "/proc/$pid/ns/net") != $(readlink "/proc/$NSPID/ns/net") ]] &&
            [[ $(cat "/proc/$pid/comm") == sleep ]] && break
        sleep 0.02
    done
    in_ns ip link add "$1" type veth peer name "p$2" netns "$pid"
    in_ns ip addr add "192.168.$2.10/24" dev "$1"; in_ns ip link set "$1" up
    "${far[@]}" ip link set lo up; "${far[@]}" ip link set "p$2" up
    "${far[@]}" ip addr add "192.168.$2.1/24" dev "p$2"
    "${far[@]}" ip addr add "$3/32" dev lo
    "${far[@]}" python3 -m http.server 8000 --directory "$S" > "$S/http-$1.log" 2>&1 &
    peers+=($!)
}
beyond lan0 70 198.51.100.1
beyond up0 72 203.0.113.1
in_ns ip route add 198.51.100.0/24 via 192.168.70.1 dev lan0
in_ns ip route add default via 192.168.72.1 dev up0
printf '[nat]\ninterfaces = ["*"]\n' > "$S/helper.toml"
in_ns "$H/routedroid-helper" --state-dir "$S/state" --policy "$S/helper.toml" serve --socket "$S/helper.sock" > "$S/helper.log" 2>&1 &
HPID=$!
wait_for_socket "$S/helper.sock"
XDG_CONFIG_HOME="$S/config" "$H/routedroidd" --notify false --socket "$S/control.sock" --helper-socket "$S/helper.sock" > "$S/daemon.log" 2>&1 &
DPID=$!
wait_for_socket "$S/control.sock"
cleanup() { kill "$DPID" 2>/dev/null; wait "$DPID" 2>/dev/null; kill "$HPID" "${peers[@]}" "$NSPID" 2>/dev/null; }
trap cleanup EXIT

rd() { env -u ANDROID_SERIAL "$H/routedroid" --socket "$S/control.sock" --json "$@"; }
# json FILE EXPRESSION: true if it holds of the document `d`.
json() { python3 -I -c 'import json,sys; d=json.load(open(sys.argv[1])); sys.exit(not eval(sys.argv[2]))' "$1" "$2"; }
phone_pings() { adb -s "$SERIAL" shell ping -c 3 -W 2 "$1" > "$S/ping-$1.log" 2>&1; }
phone_fetches() { adb -s "$SERIAL" shell "printf 'GET / HTTP/1.0\r\n\r\n' | toybox nc -w 5 $1 8000" 2>/dev/null | grep '200 OK' >/dev/null; }

# An emulator reached over TCP (as a shared lab's are) is a "network ADB"
# serial to the daemon.
transport=()
[[ $SERIAL == *:* ]] && transport=(--allow-network-adb)
rd connect "$SERIAL" --nat "${transport[@]}" > "$S/connect.json" 2>&1
check "connect --nat exit 0" [ $? -eq 0 ]
check "active, behind NAT, a private address" json "$S/connect.json" \
    "d[0]['ok'] and d[0]['nat'] is True and 'lan_if' not in d[0] and d[0]['phone_ip'].startswith('10.82.0.')"
rd status > "$S/status.json"
check "status says NAT and gives DNS" json "$S/status.json" \
    "d[0]['network']['nat'] and len(d[0]['network']['dns'])>0"
check "ping behind the first interface" phone_pings 198.51.100.1
check "ping behind the default route" phone_pings 203.0.113.1
check "TCP behind the first interface" phone_fetches 198.51.100.1
check "TCP behind the default route" phone_fetches 203.0.113.1
check "the far side saw the PC, not the phone" grep -q '^192.168.72.10 ' "$S/http-up0.log"
rd disconnect --all > "$S/disconnect.json" 2>&1
check "disconnect exit 0" [ $? -eq 0 ]
check "TUN gone" eval '! in_ns ip link show phone0 >/dev/null 2>&1'
# shellcheck disable=SC2016 # expanded by eval, inside check
check "no tables left" eval '[[ -z $(in_ns nft list tables) ]]'
# shellcheck disable=SC2016
check "forwarding as it was" eval '[[ $(in_ns cat /proc/sys/net/ipv4/conf/up0/forwarding) == 0 ]]'
rig_end
