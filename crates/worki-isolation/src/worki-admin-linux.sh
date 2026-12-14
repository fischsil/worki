#!/bin/sh
# Privileged setup for worki's User Isolation on Linux. Run as root by worki through pkexec.
# Idempotent.
#
#   worki-admin-linux.sh setup <human> <agent-user>
#   worki-admin-linux.sh remove <agent-user>   (only users worki created; deletes their home)
set -eu

GROUP=_worki_agents
SUDOERS=/etc/sudoers.d/worki
APPARMOR=/etc/apparmor.d/worki-bwrap
HOMES=/var/lib/worki-agents
MARK="worki agent"

valid_name() {
    case "$1" in
        ''|-*|*[!a-zA-Z0-9_.-]*) echo "invalid name: $1" >&2; exit 2 ;;
    esac
}

ensure_group() {
    getent group "$GROUP" >/dev/null || groupadd --system "$GROUP"
}

# A system user: no password, hidden from login screens, primary group of its own kind rather
# than one the human's files are shared with.
ensure_user() {
    user=$1
    if ! getent passwd "$user" >/dev/null; then
        mkdir -p "$HOMES"
        chmod 755 "$HOMES"
        useradd --system --gid "$GROUP" --create-home --home-dir "$HOMES/$user" \
            --shell /bin/bash --comment "$MARK" "$user"
    fi
    gid=$(getent group "$GROUP" | cut -d: -f3)
    [ "$(id -g "$user")" = "$gid" ] || usermod --gid "$GROUP" "$user"
    home=$(getent passwd "$user" | cut -d: -f6)
    mkdir -p "$home"
    chown "$user:$GROUP" "$home"
    chmod 700 "$home"
}

created_by_worki() {
    entry=$(getent passwd "$1") || return 1
    gid=$(getent group "$GROUP" | cut -d: -f3)
    [ "$(printf '%s' "$entry" | cut -d: -f5)" = "$MARK" ] && [ "$(printf '%s' "$entry" | cut -d: -f4)" = "$gid" ]
}

install_sudoers() {
    human=$1
    tmp=$(mktemp /tmp/worki-sudoers.XXXXXX)
    printf '# Managed by worki: lets %s run commands as worki agent users, nothing more.\n%s ALL=(%%%s) NOPASSWD: ALL\n' \
        "$human" "$human" "$GROUP" >"$tmp"
    visudo -cf "$tmp" >/dev/null
    install -m 0440 -o root -g root "$tmp" "$SUDOERS"
    rm -f "$tmp"
}

# Ubuntu only lets programs with an AppArmor profile that says so create user namespaces, and
# bwrap needs one. Skipped where nothing restricts them or another profile already covers bwrap.
install_apparmor() {
    [ "$(cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns 2>/dev/null)" = 1 ] || return 0
    command -v apparmor_parser >/dev/null || return 0
    grep -lsx '.*profile .*/usr/bin/bwrap.*' /etc/apparmor.d/* | grep -qvx "$APPARMOR" && return 0
    cat >"$APPARMOR" <<'PROFILE'
# Managed by worki: lets bubblewrap create the user namespace User Isolation runs agents in.
abi <abi/4.0>,
include <tunables/global>

profile worki-bwrap /usr/bin/bwrap flags=(unconfined) {
  userns,
}
PROFILE
    apparmor_parser -r "$APPARMOR"
}

remove_apparmor() {
    [ -e "$APPARMOR" ] || return 0
    apparmor_parser -R "$APPARMOR" 2>/dev/null || true
    rm -f "$APPARMOR"
}

cmd=${1:-}
case "$cmd" in
    setup)
        human=$2 user=$3
        valid_name "$human"
        valid_name "$user"
        command -v sudo >/dev/null || { echo "sudo is not installed" >&2; exit 4; }
        ensure_group
        ensure_user "$user"
        install_sudoers "$human"
        install_apparmor
        ;;
    remove)
        user=$2
        valid_name "$user"
        if ! created_by_worki "$user"; then
            echo "$user was not created by worki; refusing to remove it" >&2
            exit 3
        fi
        pkill -9 -u "$user" 2>/dev/null || true
        userdel --remove "$user" 2>/dev/null || userdel "$user"
        gid=$(getent group "$GROUP" | cut -d: -f3)
        if ! getent passwd | cut -d: -f4 | grep -qx "$gid"; then
            groupdel "$GROUP" 2>/dev/null || true
            rm -f "$SUDOERS"
            remove_apparmor
        fi
        ;;
    *)
        echo "usage: $0 setup <human> <agent-user> | remove <agent-user>" >&2
        exit 2
        ;;
esac
