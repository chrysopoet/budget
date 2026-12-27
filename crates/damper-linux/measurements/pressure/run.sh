#!/bin/sh
# One isolated cgroup per guest. No mounts or pressure on the host.
set -eu
case "$1" in
    idle) high=max ;;
    limited|partial) high=16777216 ;;
    *) exit 2 ;;
esac
exec smolvm machine run --image alpine -- sh -ec '
    cd /sys/fs/cgroup
    echo +memory > cgroup.subtree_control
    mkdir trial
    cd trial
    echo 134217728 > memory.max
    echo "$1" > memory.high
    if test "$2" = partial; then
        sh -ec "echo \$\$ >cgroup.procs; exec yes" >/dev/null &
        peer=$!
    fi
    sh -ec "echo \$\$ >cgroup.procs; exec dd if=/dev/zero of=/dev/shm/data bs=1M count=48" 2>/dev/null &
    child=$!
    sleep 5
    some=$(awk "/^some /{print \$2}" memory.pressure)
    full=$(awk "/^full /{print \$2}" memory.pressure)
    high=$(awk "/^high /{print \$2}" memory.events)
    oom=$(awk "/^oom /{print \$2}" memory.events)
    test "$oom" = 0
    test -s /dev/shm/data
    kill "$child" 2>/dev/null || :
    wait "$child" || :
    if test "$2" = partial; then
        kill "$peer"
        wait "$peer" || :
    fi
    printf "{\"some\":%s,\"full\":%s,\"events\":%s,\"oom\":%s}\n" "${some#avg10=}" "${full#avg10=}" "$high" "$oom"
' sh "$high" "$1"
