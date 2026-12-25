#!/usr/bin/env bash
set -euo pipefail

purge=false
for argument in "$@"; do
    case "$argument" in
        --purge) purge=true ;;
        *)
            echo "usage: ./uninstall.sh [--purge]"
            echo "  --purge  also delete OneRice settings, tiles and history"
            [[ $argument == -h || $argument == --help ]] && exit 0
            exit 2
            ;;
    esac
done

[[ $EUID -ne 0 ]] || { echo "uninstall: run as your normal user, not root" >&2; exit 1; }
[[ -n ${HOME:-} ]] || { echo "uninstall: HOME is not set" >&2; exit 1; }

state_home=${XDG_STATE_HOME:-$HOME/.local/state}
config_home=${XDG_CONFIG_HOME:-$HOME/.config}
record=$state_home/onerice-install
kept=false

checksum() {
    sha256sum -- "$1" | cut -d' ' -f1
}

forget() {
    rm -f -- "$record/$1.sum" "$record/$1.path" "$record/$1.backup" "$record/$1.include"
}

restore_hyprland() {
    [[ -f $record/hyprland.path ]] || return 0
    local target include
    target=$(<"$record/hyprland.path")
    include=$(<"$record/hyprland.include")
    if [[ ! -f $target ]]; then
        echo "skipped $target: it no longer exists; backup kept"
        kept=true
        return 0
    fi
    if [[ $(checksum "$target") == "$(<"$record/hyprland.sum")" ]]; then
        cat -- "$record/hyprland.backup" >"$target"
        forget hyprland
        echo "restored $target"
    else
        local edited
        edited=$(mktemp)
        grep -Fxv -- "$include" "$target" >"$edited" || true
        cat -- "$edited" >"$target"
        rm -f -- "$edited" "$record/hyprland.path" "$record/hyprland.sum" "$record/hyprland.include"
        echo "removed the OneRice line from $target and kept your later edits"
        kept=true
    fi
}

remove() {
    local name=$1 target
    [[ -f $record/$name.path ]] || return 0
    target=$(<"$record/$name.path")
    if [[ -e $target ]] && [[ $(checksum "$target") != "$(<"$record/$name.sum")" ]]; then
        echo "kept $target: it was changed after installation"
        kept=true
        return 0
    fi
    if [[ -f $record/$name.backup ]]; then
        mkdir -p -- "$(dirname -- "$target")"
        cp -p -- "$record/$name.backup" "$target"
        echo "restored $target"
    else
        rm -f -- "$target"
        echo "removed $target"
    fi
    forget "$name"
}

if [[ -d $record ]]; then
    if [[ -f $record/binary.path ]]; then
        binary=$(<"$record/binary.path")
        if [[ -x $binary ]] && [[ $(checksum "$binary") == "$(<"$record/binary.sum")" ]]; then
            "$binary" quit 2>/dev/null || true
        fi
    fi
    restore_hyprland
    remove module
    remove rofi
    remove desktop
    remove binary
    rmdir -- "$record" 2>/dev/null || kept=true
else
    echo "OneRice is not installed"
fi

if $purge; then
    rm -rf -- "$config_home/onerice" "$state_home/onerice"
    echo "deleted OneRice settings and state"
fi
if $kept; then
    echo "remaining backups and records: $record"
fi
