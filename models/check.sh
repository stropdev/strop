#!/bin/sh
# The model gate (#515): TLC over models/Bridge*.tla.
#
# models/NAME.cfg is a protocol check and must pass. models/mutants/NAME-*.cfg
# carries one `\* expect:` line and must FAIL exactly that way:
#   expect: invariant X   exit 12, "Invariant X is violated", and X the only invariant
#   expect: property X    exit 13, the temporal property X violated, the only property
#   expect: deadlock      exit 11, "Deadlock reached", no invariant, no property
# A parse error, another violation or a pass fails the gate, so each mutant
# calibrates one property: a model that cannot reject its mutant is deleted.
#
#   check.sh /path/to/tla2tools.jar [config...]     TLC_WORKERS (default 2)
set -eu
jar=${1:?usage: check.sh /path/to/tla2tools.jar [config...]}
shift
root=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT HUP INT TERM
# TLC writes states and traces beside what it reads: run it on a private copy.
cp -R "$root/." "$work/"
workers=${TLC_WORKERS:-2}

run() {
    module=$(basename "$1" .cfg)
    module=${module%%-*}.tla
    log="$work/$(echo "$1" | tr / _).log"
    status=0
    (cd "$work" && java -Xmx4g -XX:+UseParallelGC -cp "$jar" tlc2.TLC -cleanup -workers "$workers" \
        -metadir "$work/states" -config "$1" "$module") >"$log" 2>&1 || status=$?
}
fail() {
    cat "$log"
    echo "FAIL: $1" >&2
    exit 1
}
summary() {
    sed -n 's/^\([0-9]*\) states generated, \([0-9]*\) distinct states found.*/\1 generated, \2 distinct/p' "$log" | tail -1
}

if [ "$#" -gt 0 ]; then
    configs=$*
else
    configs=$(cd "$work" && ls Bridge*.cfg mutants/*.cfg)
fi
for name in $configs; do
    start=$(date +%s)
    run "$name"
    secs=$(($(date +%s) - start))
    case "$name" in
    mutants/*)
        expect=$(sed -n 's/^\\\* expect: //p' "$work/$name")
        kind=${expect%% *}
        what=${expect#* }
        case "$kind" in
        invariant)
            [ "$status" -eq 12 ] && grep -q "Invariant $what is violated" "$log" \
                && [ "$(grep -c '^INVARIANT' "$work/$name")" -eq 1 ] && grep -qx "INVARIANT $what" "$work/$name" \
                || fail "$name must violate the invariant $what and nothing else"
            ;;
        property)
            [ "$status" -eq 13 ] && grep -q 'Temporal properties were violated' "$log" \
                && ! grep -q '^INVARIANT' "$work/$name" && grep -qx "PROPERTY $what" "$work/$name" \
                || fail "$name must violate the property $what and nothing else"
            ;;
        deadlock)
            [ "$status" -eq 11 ] && grep -q 'Deadlock reached' "$log" \
                && ! grep -q '^INVARIANT\|^PROPERTY' "$work/$name" \
                || fail "$name must deadlock"
            ;;
        *) fail "$name has no \`\\* expect:\` line" ;;
        esac
        echo "rejected: $name ($expect; $(summary); ${secs}s)"
        ;;
    *)
        [ "$status" -eq 0 ] && grep -q 'Model checking completed. No error has been found' "$log" \
            || fail "$name must pass"
        echo "pass: $name ($(summary); ${secs}s)"
        ;;
    esac
done
