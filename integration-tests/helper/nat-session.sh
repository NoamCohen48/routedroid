#!/usr/bin/env bash
# NAT sessions: the phone gets a private address and the host masquerades it
# out of every interface the policy allows, unprivileged, in netns.
#
#   ./nat-session.sh
#
#   host: hv   192.168.70.10 — lan: 192.168.70.1, and 198.51.100.1 behind it
#         up0  192.168.72.10 — up:  192.168.72.1, and 203.0.113.1 (default route)
#         off  192.168.73.10 — off: 192.168.73.1 (not in the policy)
#         vpn0 192.168.74.10 — vpn: 192.168.74.1 (comes up during a session)
#
# No namespace but the host's knows the NAT subnet, so a reply proves the
# request left masqueraded. Checks: traffic through two interfaces at once;
# an interface outside the policy stays unreachable; an interface that
# appears later is claimed; the LAN cannot reach the phone or use the host
# as a router; two phones get two addresses; and nothing is left behind.
set -u -o pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
BIN=${BIN:-$HERE/../../host/target/release/routedroid-helper}
CLIENT=${CLIENT:-$HERE/../../host/target/release/routedroid-helper-client}
if [[ $(id -u) -ne 0 && ${RD_REEXEC:-0} -ne 1 ]]; then
    export RD_REEXEC=1
    # shellcheck disable=SC2016 # $0 and $@ belong to the inner shell
    exec unshare -Urnm --propagation unchanged bash -c \
        'mount -t tmpfs none /run && mkdir -p /run/netns && exec "$0" "$@"' "$0" "$@"
fi
# shellcheck source-path=SCRIPTDIR source=../lib.sh
source "$HERE/../lib.sh"
rig_tmp nat-session
H=rdhost
ip netns add $H; ip -n $H link set lo up
in_h() { ip netns exec $H "$@"; }
# A new namespace takes forwarding from the real host; start with none.
in_h sysctl -qw net.ipv4.ip_forward=0
# network HOST_IF PEER_NS N: a veth to a namespace of its own, 192.168.N.0/24.
network() {
    ip netns add "$2"; ip -n "$2" link set lo up
    ip link add "$1" netns $H type veth peer name "p$3" netns "$2"
    ip -n $H addr add "192.168.$3.10/24" dev "$1"; ip -n "$2" addr add "192.168.$3.1/24" dev "p$3"
    ip -n $H link set "$1" up; ip -n "$2" link set "p$3" up
}
network hv rdlan 70; network up0 rdup 72; network off rdoff 73
ip -n rdlan addr add 198.51.100.1/32 dev lo; ip -n rdup addr add 203.0.113.1/32 dev lo
# A way back, so that only the host's own rules keep the LAN out.
ip -n rdup route add 192.168.70.0/24 via 192.168.72.10
ip -n $H route add default via 192.168.72.1 dev up0
ip -n $H route add 198.51.100.0/24 via 192.168.70.1 dev hv
printf '[nat]\ninterfaces = ["hv", "up0", "vpn0"]\n' > "$S/helper.toml"

"${BIN}" --version > /dev/null || { echo "build the helper first"; exit 1; }
in_h "$BIN" --state-dir "$S/state" --policy "$S/helper.toml" --crash-file "$S/crash-at" \
    serve --socket "$S/helper.sock" >> "$S/helper.log" 2>&1 &
HPID=$!
trap 'kill $HPID 2>/dev/null' EXIT
wait_for_socket "$S/helper.sock"

forwarding() { in_h cat "/proc/sys/net/ipv4/conf/$1/forwarding"; }
snapshot() {
    in_h ip -4 -o addr; in_h ip -4 route show table all; in_h ip -4 rule; in_h nft list tables
    for i in hv up0 off; do echo "$i $(forwarding $i)"; done
}
snapshot > "$S/before"
baseline() { snapshot > "$S/after"; diff "$S/before" "$S/after"; }
# client NAME SERIAL ARGS...: one session, in the foreground.
client() {
    local name=$1 serial=$2; shift 2
    in_h "$CLIENT" --socket "$S/helper.sock" --serial "$serial" "$@" > "$S/c-$name.log" 2>&1
}
client_bg() {
    local name=$1 serial=$2; shift 2
    ( exec ip netns exec $H "$CLIENT" --socket "$S/helper.sock" --serial "$serial" "$@" > "$S/c-$name.log" 2>&1 ) &
}
started() { local _; for _ in $(seq 1 100); do grep -q ^STARTED "$S/c-$1.log" && return 0; sleep 0.1; done; return 1; }
# reaches NAME TARGET: a phone's echoes to TARGET are all answered.
reaches() { client "$1" rig-a --nat --bench 20 --bench-target "$2"; }

echo "== traffic"
check "through hv, to a host behind its router" reaches lan 198.51.100.1
check "through up0, the default route"          reaches up 203.0.113.1
check "an interface outside the policy: no"     eval "! reaches off 192.168.73.1"
check "baseline restored"                       eventually baseline

echo "== a held session"
client_bg a rig-a --nat --hold 300; APID=$!
check "started"                              started a
check "private address from the NAT subnet"  grep -q "phone_ip=10.82.0.2 host_ip=10.82.0.1/24" "$S/c-a.log"
check "forwarding claimed on hv and up0"     eval "[[ \$(forwarding hv) == 1 && \$(forwarding up0) == 1 ]]"
check "never on the one outside the policy"  eval "[[ \$(forwarding off) == 0 ]]"
ip -n rdlan route add 10.82.0.0/24 via 192.168.70.10
ip -n rdlan route add 203.0.113.0/24 via 192.168.70.10
check "the LAN cannot reach the phone"       eval "! ip netns exec rdlan ping -c1 -W1 10.82.0.2 > /dev/null"
check "nor route through the host"           eval "! ip netns exec rdlan ping -c1 -W1 203.0.113.1 > /dev/null"
ip -n rdlan route del 10.82.0.0/24; ip -n rdlan route del 203.0.113.0/24
client_bg b rig-b --nat --hold 300; BPID=$!
check "a second phone starts"                started b
check "with the next address"                grep -q "phone_ip=10.82.0.3 " "$S/c-b.log"
network vpn0 rdvpn 74
check "an interface that came up is claimed" eventually eval "[[ \$(forwarding vpn0) == 1 ]]"
kill -INT $APID; wait $APID
check "A stopped"                            grep -q ^STOPPED "$S/c-a.log"
check "B keeps the forwarding it needs"      eval "[[ \$(forwarding hv) == 1 && \$(forwarding vpn0) == 1 ]]"
kill -INT $BPID; wait $BPID
check "B stopped"                            grep -q ^STOPPED "$S/c-b.log"
check "vpn0 as it was"                       eventually eval "[[ \$(forwarding vpn0) == 0 ]]"
ip netns del rdvpn
check "baseline restored"                    eventually baseline
rig_end
