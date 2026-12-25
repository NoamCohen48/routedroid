#!/usr/bin/env bash
# The host around a session: what else is on the LAN and on the computer, and
# what changes there while a phone is connected. No root: a user namespace
# holding the PC (lan0, wlan0 on the same LAN; vm0, a network that is not the
# LAN's business) and a second one holding a LAN host.
#
#   ./host-changes.sh
#
# Checks: the PC answers ARP for the phone and for nobody else, also with two
# interfaces on one LAN; the LAN cannot use the PC as a router while a phone
# is connected; forwarding someone else turned on (Docker) is neither blocked
# nor switched off again, not even by the cleanup after a crash and a reboot;
# a session survives losing its LAN address or its cable for a moment, and
# ends with a reason when the address changed or the interface went down.
set -u -o pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
# shellcheck source-path=SCRIPTDIR source=../lib.sh
source "$HERE/../lib.sh"
# Both binaries come from `cargo build --release -p routedroid-helper --features testing`.
BIN=$(realpath "${BIN:-$HERE/../../host/target/release/routedroid-helper}")
CLIENT=$(realpath "${CLIENT:-$HERE/../../host/target/release/routedroid-helper-client}")
rig_tmp host
PC=10.90.0.1; PHONE=10.90.0.8; NOBODY=10.90.0.50; VM=192.168.122.9

userns_start || exit 1
trap 'kill ${HPID:-} ${CPID:-} $LANPID $NSPID 2>/dev/null' EXIT
( exec "${NS[@]}" unshare -n sleep infinity ) & LANPID=$!
in_lan() { nsenter -t "$NSPID" -U --preserve-credentials nsenter -t "$LANPID" -n "$@"; }
lan_ready() { [[ $(in_lan readlink /proc/self/ns/net 2>/dev/null) != $(in_ns readlink /proc/self/ns/net) ]] && in_lan true 2>/dev/null; }
eventually lan_ready || { echo "the LAN's namespace did not come up" >&2; exit 1; }

in_lan ip link add br0 type bridge
for i in lan0 wlan0; do
    in_ns ip link add $i type veth peer name h$i netns "$LANPID"
    in_lan ip link set h$i master br0; in_lan ip link set h$i up
    in_ns ip link set $i up
done
in_lan ip addr add 10.90.0.77/24 dev br0; in_lan ip link set br0 up
in_ns ip link add vm0 type dummy
in_ns ip addr add 192.168.122.1/24 dev vm0; in_ns ip link set vm0 up
in_ns ip neigh add $VM lladdr 02:00:00:00:00:09 dev vm0
in_lan ip route add 192.168.122.0/24 via $PC
in_ns ip addr add $PC/24 dev lan0
# The namespace starts with the host's own settings; here nothing forwards.
in_ns sh -c 'echo 1 > /proc/sys/net/ipv4/ip_forward; echo 0 > /proc/sys/net/ipv4/ip_forward
             for i in all default lan0 wlan0; do echo 2 > /proc/sys/net/ipv4/conf/$i/rp_filter; done'

cd "$S" || exit 1
printf '[[interface]]\nname = "lan0"\nphone_addresses = ["10.90.0.0/24"]\n' > helper.toml
HELPER=("${NS[@]}" "$BIN" --state-dir "$S/state" --policy "$S/helper.toml" --crash-file "$S/crash-at")
serve() { rm -f s.sock; "${HELPER[@]}" serve --socket ./s.sock >> helper.log 2>&1 & HPID=$!; wait_for_socket ./s.sock; }
serve

connect() { # connect NAME
    ( exec "${NS[@]}" "$CLIENT" --socket ./s.sock --lan-if lan0 --phone-ip $PHONE --tun phone0 --hold 120 > "c-$1.log" 2>&1 ) & CPID=$!
    LOG=c-$1.log
    check "session $1 started" eventually grep -q ^STARTED "$LOG"
}
stop() { kill -INT $CPID; wait $CPID; check "and stopped cleanly" grep -q ^STOPPED "$LOG"; }
within() { local i; for ((i = 0; i < $1 * 5; i++)); do "${@:2}" && return 0; sleep 0.2; done; return 1; }
answered() { in_lan ip neigh flush all; in_lan ping -c1 -W1 "$1" >/dev/null 2>&1; in_lan ip neigh show "$1" | grep -q lladdr; }
unanswered() { ! answered "$1"; }
forwarding() { [[ $(in_ns cat /proc/sys/net/ipv4/conf/lan0/forwarding) == "$1" ]]; }
vm_packets() { in_ns ip -s -j link show vm0 | python3 -c 'import json,sys; print(json.load(sys.stdin)[0]["stats64"]["tx"]["packets"])'; }
lan_reaches_vm() { local before; before=$(vm_packets); in_lan ping -c3 -i0.2 -W1 $VM >/dev/null 2>&1; [[ $(vm_packets) -gt $before ]]; }
lan_kept_out() { ! lan_reaches_vm; }
phone_routed() { in_ns ip -4 route show $PHONE | grep -q phone0; }
alive() { kill -0 $CPID 2>/dev/null; }

echo "== the LAN cannot use the PC as a router"
check "not before" lan_kept_out
connect plain
check "the phone is answered for"      answered $PHONE
check "an unused address is not"       unanswered $NOBODY
check "forwarding is on"               forwarding 1
check "nor while a phone is connected" lan_kept_out

echo "== Docker starts meanwhile"
in_ns sysctl -qw net.ipv4.ip_forward=1
check "its forwarding works"           within 3 lan_reaches_vm
stop
check "and outlives the session"       forwarding 1
check "for real"                       lan_reaches_vm
connect docker
check "a session on a forwarding host blocks nobody" lan_reaches_vm
stop
check "and leaves it forwarding"       forwarding 1
in_ns sysctl -qw net.ipv4.ip_forward=0

echo "== the LAN address goes and comes back"
connect address
in_ns ip addr del $PC/24 dev lan0; sleep 1
check "the route went with it"         eval '! phone_routed'
in_ns ip addr add $PC/24 dev lan0
check "the route is back"              within 5 phone_routed
check "the phone is answered for"      within 5 answered $PHONE
check "same session"                   alive

echo "== the cable is pulled and put back"
in_lan ip link set hlan0 down; sleep 1
in_lan ip link set hlan0 up
check "the phone is answered for"      within 10 answered $PHONE
check "same session"                   alive
stop
check "everything undone" eval '[[ -z $(in_ns ip -4 neigh show proxy) && -z $(in_ns ip -4 route show table all proto 82) ]]'
check "forwarding off again"           forwarding 0

echo "== the LAN address changes"
connect moved
in_ns ip addr del $PC/24 dev lan0; in_ns ip addr add 10.90.0.2/24 dev lan0
gone() { ! alive; }
check "the session ends"               within 20 gone
check "and says why" grep -q "address on lan0 changed from $PC to 10.90.0.2" "$LOG"
check "nothing left"                   "${HELPER[@]}" check
in_ns ip addr del 10.90.0.2/24 dev lan0; in_ns ip addr add $PC/24 dev lan0

echo "== the interface is switched off"
connect down
in_ns ip link set lan0 down
check "the session ends"               within 5 gone
check "and says why"                   grep -qi "network is down" "$LOG"
check "nothing left"                   "${HELPER[@]}" check
in_ns ip link set lan0 up

echo "== two interfaces on one LAN, the other preferred"
in_ns ip addr add 10.90.0.3/24 dev wlan0 metric 50
in_ns ip route del 10.90.0.0/24 dev lan0; in_ns ip route add 10.90.0.0/24 dev lan0 src $PC metric 100
connect twonics
check "the phone is answered for"      answered $PHONE
check "an unused address is not"       unanswered $NOBODY
stop
in_ns ip link set wlan0 down

echo "== a crash, then a boot that forwards by configuration"
connect crashed
kill -KILL $HPID; wait $HPID 2>/dev/null; wait $CPID 2>/dev/null
# Another boot, as far as the helper can tell.
sed -i 's/"boot":"[^"]*"/"boot":"an-earlier-boot"/' state/sysctl/*.json
in_ns sysctl -qw net.ipv4.ip_forward=1
check "cleanup succeeds"               "${HELPER[@]}" cleanup
check "and leaves forwarding on"       forwarding 1
check "no claims left"                 eval '! compgen -G "state/sysctl/*.json" >/dev/null'

echo; rig_end
