#!/usr/bin/env bash
# Multi-session: two sessions on one LAN interface through one helper (the
# `--socket` stand-in for systemd's Accept=yes instances), run in an
# unprivileged user+network namespace.
#
#   ./multi-session.sh
#
# Checks: both TUNs and both per-session nft tables coexist; the LAN
# interface's forwarding is recorded once and restored only when
# the last session ends (and left alone by the first one to end); a phone
# cannot reach the other phone through the host (its own routing table
# holds only the LAN); a TUN name or phone address in use is refused, and a
# controller that names no TUN gets the next free one; one controller's death
# undoes only its session; doctor finds and repairs what a session whose record
# was lost left behind.
set -u -o pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
# shellcheck source-path=SCRIPTDIR source=../lib.sh
source "$HERE/../lib.sh"
# Both binaries come from `cargo build --release -p routedroid-helper --features testing`.
BIN=${BIN:-$HERE/../../host/target/release/routedroid-helper}
CLIENT=${CLIENT:-$HERE/../../host/target/release/routedroid-helper-client}
rig_tmp multi
LAN_IF=lan0; HOST_IP=10.90.0.1; A_IP=10.90.0.7; B_IP=10.90.0.8

userns_start || exit 1
in_ns ip link add $LAN_IF type dummy
in_ns ip addr add $HOST_IP/24 dev $LAN_IF
in_ns ip link set $LAN_IF up
printf '[[interface]]\nname = "%s"\nphone_addresses = ["10.90.0.0/24"]\n' $LAN_IF > "$S/helper.toml"
HELPER=("${NS[@]}" "$BIN" --state-dir "$S/state" --policy "$S/helper.toml" --crash-file "$S/crash-at")
"${HELPER[@]}" serve --socket "$S/helper.sock" > "$S/helper.log" 2>&1 &
HPID=$!
wait_for_socket "$S/helper.sock"
trap 'kill $HPID 2>/dev/null; kill $NSPID 2>/dev/null' EXIT

sysctl_of() { in_ns cat "/proc/sys/net/ipv4/conf/$LAN_IF/$1"; }
sysctl_is() { [[ $(sysctl_of "$1") == "$2" ]]; }
# The namespace inherits the host's defaults, so "restored" means back to these, not to 0.
BASE_FWD=$(sysctl_of forwarding)
echo "baseline: forwarding=$BASE_FWD"
client() { # client NAME TUN PHONE_IP args...
    local name=$1 tun=$2 ip=$3; shift 3
    in_ns "$CLIENT" --socket "$S/helper.sock" --lan-if $LAN_IF --phone-ip "$ip" --tun "$tun" "$@" > "$S/client-$name.log" 2>&1
}
# Background client whose pid ($!) is the client process itself (nsenter execs it), so it can be signalled.
client_bg() {
    local name=$1 tun=$2 ip=$3; shift 3
    ( exec "${NS[@]}" "$CLIENT" --socket "$S/helper.sock" --lan-if $LAN_IF --phone-ip "$ip" --tun "$tun" "$@" > "$S/client-$name.log" 2>&1 ) &
}
started() { local _; for _ in $(seq 1 50); do grep -q ^STARTED "$S/client-$1.log" && return 0; sleep 0.1; done; return 1; }
records() { find "$S/state" -name '*.json' | wc -l; }
link_up() { in_ns ip link show "$1" >/dev/null 2>&1; }
no_link() { ! link_up "$1"; }
has_table() { in_ns nft list tables | grep -q "routedroid_$1"; }
no_table() { ! has_table "$1"; }
routed_via() { in_ns ip -4 route show "$1/32" | grep -q "$2"; }
forwarding_held_by() { sysctl_is forwarding 1 && [[ $(records) -eq $1 ]]; }
# The probe phone's own table: the LAN, and no route at all to B's TUN.
egress_via_lan() { in_ns ip -4 route get 10.90.0.50 from 10.90.0.9 iif phone2 | grep -q "dev $LAN_IF table"; }
no_path_to_b() { ! in_ns ip -4 route get "$B_IP" from 10.90.0.9 iif phone2 >/dev/null 2>&1; }
# proxies [IP...]: the host answers ARP for exactly these.
# shellcheck disable=SC2120 # called through check, which shellcheck does not follow
proxies() { [[ $(in_ns ip -4 neigh show proxy | awk '{print $1}' | sort | xargs) == "$*" ]]; }
# shellcheck disable=SC2119 # no arguments: for no address
baseline() { proxies && sysctl_is forwarding "$BASE_FWD"; }

echo "== two sessions up"
client_bg a phone0 $A_IP --hold 60; APID=$!
check "A started" started a
client_bg b phone1 $B_IP --hold 60; BPID=$!
check "B started" started b
check "both TUNs exist"            eval 'link_up phone0 && link_up phone1'
check "one nft table per session"  eval 'has_table phone0 && has_table phone1'
check "forwarding on, held by two" forwarding_held_by 2
check "ARP is answered for each phone" proxies $A_IP $B_IP
check "route per phone"            eval "routed_via $A_IP phone0 && routed_via $B_IP phone1"

echo "== phone A cannot reach phone B through the host"
client_bg probe phone2 10.90.0.9 --bench 20 --bench-target $B_IP --hold 2; PPID_=$!
check "probe started"              started probe
check "its egress is the LAN only" egress_via_lan
check "and B is no route for it"   no_path_to_b
wait $PPID_
check "probe got no replies"       grep -q "replies=0" "$S/client-probe.log"
check "probe session torn down"    eventually no_link phone2

echo "== refusals"
client dup-tun phone0 10.90.0.10; check "duplicate TUN refused" grep -q "already exists" "$S/client-dup-tun.log"
client dup-ip phone3 $A_IP;      check "duplicate phone address refused" grep -q "already has a host route" "$S/client-dup-ip.log"

echo "== another user's daemon, which cannot know phone0 and phone1 are taken"
in_ns "$CLIENT" --socket "$S/helper.sock" --lan-if $LAN_IF --phone-ip 10.90.0.11 > "$S/client-any.log" 2>&1
check "it gets the next free TUN"  grep -q "^STARTED .*tun=phone2 " "$S/client-any.log"
check "and stopped cleanly"        grep -q ^STOPPED "$S/client-any.log"

echo "== first session ends; shared sysctls stay for the survivor"
kill -INT $BPID; wait $BPID; check "B stopped cleanly" grep -q ^STOPPED "$S/client-b.log"
check "phone1 gone, phone0 stays"  eval 'no_link phone1 && link_up phone0'
check "B's nft table gone"         no_table phone1
check "forwarding still on, one holder" forwarding_held_by 1
check "ARP is answered for A only" proxies $A_IP
check "A's table and route intact" eval "has_table phone0 && routed_via $A_IP phone0"

echo "== last session ends; baseline restored"
kill -INT $APID; wait $APID; check "A stopped cleanly" grep -q ^STOPPED "$S/client-a.log"
check "no proxy ARP left"          proxies
check "forwarding restored"        sysctl_is forwarding "$BASE_FWD"
check "no records left"            [ "$(records)" -eq 0 ]
check "no tables left"             no_table ''

echo "== one controller's death undoes only its session"
client_bg a2 phone0 $A_IP --hold 60; APID=$!
check "A2 started" started a2
client_bg b2 phone1 $B_IP --hold 60; BPID=$!
check "B2 started" started b2
# The helper serves B's session in its own task; B's controller dying undoes B only.
kill -KILL $BPID; wait $BPID 2>/dev/null; sleep 1
check "B's TUN gone after its client died" no_link phone1
check "A's TUN and table survive"  eval 'link_up phone0 && has_table phone0'
check "ARP still answered for A"   proxies $A_IP
kill -INT $APID; wait $APID; check "A stopped cleanly" grep -q ^STOPPED "$S/client-a2.log"
check "baseline restored after all" baseline
check "helper check passes"        "${HELPER[@]}" check

echo "== doctor: leftovers whose record is gone"
check "doctor finds nothing"       "${HELPER[@]}" doctor
echo active > "$S/crash-at"
client crashed phone0 $A_IP --hold 30
wait $HPID 2>/dev/null
rm -f "$S/crash-at" "$S"/state/*.json
"${HELPER[@]}" doctor > "$S/doctor.txt" 2>&1
check "doctor names the table"     grep -q "would: delete table inet routedroid_phone0" "$S/doctor.txt"
check "and the egress"             grep -q "would: delete rule from $A_IP and table" "$S/doctor.txt"
check "and the proxy ARP entry"    grep -q "would: delete proxy ARP entry $A_IP" "$S/doctor.txt"
check "and changed nothing"        has_table phone0
"${HELPER[@]}" doctor --repair > "$S/repair.txt" 2>&1
check "repair says what it did"    grep -q "done: delete table inet routedroid_phone0" "$S/repair.txt"
check "no tables left"             no_table ''
check "no rules left"              eval "! in_ns ip -4 rule | grep -q 'proto 82'"
check "no proxy ARP left"          proxies
# What forwarding was before is only in the record, so it stays on.
in_ns sh -c "echo $BASE_FWD > /proc/sys/net/ipv4/conf/$LAN_IF/forwarding"
check "doctor finds nothing now"   "${HELPER[@]}" doctor
rig_end
