#!/bin/sh
# Run only after draining requests. Accept a previously verified local release.
set -eu
umask 077
base="$HOME/.local/share/serveshiftai"
version=${1:?Supply a release directory name}
port=${2:-8484}
case "$version" in ''|.*|*[!a-zA-Z0-9._-]*) exit 2;; esac
case "$port" in ''|*[!0-9]*) exit 2;; esac
cd "$base"
exec 9>activation.lock
flock -n 9 || exit 1
test -x "releases/$version/serveshiftai"
old=$(readlink current)
test -x "$old/serveshiftai"
systemctl --user is-active --quiet serveshiftai.service
systemctl --user start serveshiftai-backup.service
switch_release() {
    ln -s "$1" ".next-$$" || return 1
    mv -Tf ".next-$$" current || return 1
    systemctl --user restart serveshiftai.service || return 1
    for attempt in $(seq 1 20); do
        if systemctl --user is-active --quiet serveshiftai.service &&
           curl --noproxy '*' -fsS --max-time 2 "http://127.0.0.1:$port/health" 2>/dev/null |
              python3 -c 'import json,sys; sys.exit(json.load(sys.stdin).get("ok") is not True)' 2>/dev/null
        then
            return 0
        fi
        sleep 1
    done
    return 1
}
if ! switch_release "releases/$version"; then
    echo "Health check failed. Switching back to previous release." >&2
    switch_release "$old" || echo "Manual recovery required." >&2
    exit 1
fi
