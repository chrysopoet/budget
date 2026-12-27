#!/bin/sh
# Require independent evidence of the charger state before accepting a trace.
set -eu
case "$1" in
    ac) expected=Yes ;;
    battery) expected=No ;;
    *) exit 2 ;;
esac
connected=$(/usr/sbin/ioreg -r -c AppleSmartBattery |
    awk '/"ExternalConnected" = / {print $NF}')
if [ "$connected" != "$expected" ]; then
    echo "Missing or inconsistent battery controller state for $1" >&2
    exit 3
fi
