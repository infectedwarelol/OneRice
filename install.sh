#!/usr/bin/env bash
set -euo pipefail

usage() {
    echo "usage: ./install.sh [--hyprland]"
    echo "  --hyprland  start OneRice with Hyprland and bind SUPER + Home, SUPER + O, SUPER + D and ALT + Tab"
}

fail() {
    echo "install: $1" >&2
    exit 1
}

hyprland=false
for argument in "$@"; do
    case "$argument" in
        --hyprland) hyprland=true ;;
        -h | --help) usage; exit 0 ;;
        *) usage >&2; exit 2 ;;
    esac
done

[[ $EUID -ne 0 ]] || fail "run as your normal user, not root"
[[ ${HOME:-} =~ ^/[A-Za-z0-9._/@+-]+$ ]] || fail "HOME contains characters that are not supported"

project=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
data_home=${XDG_DATA_HOME:-$HOME/.local/share}
config_home=${XDG_CONFIG_HOME:-$HOME/.config}
record=${XDG_STATE_HOME:-$HOME/.local/state}/onerice-install
binary=$HOME/.local/bin/onerice
hyprland_config=$config_home/hypr/hyprland.lua
hyprland_module=$config_home/hypr/onerice.lua
include="dofile(\"$hyprland_module\")"

for path in "$data_home" "$config_home" "$record"; do
    [[ $path =~ ^/[A-Za-z0-9._/@+-]+$ ]] || fail "unsupported path: $path"
done
command -v cargo >/dev/null || fail "cargo is missing (package: rust)"
command -v pkg-config >/dev/null || fail "pkg-config is missing (package: pkgconf)"
pkg-config --exists gtk4 || fail "GTK 4 is missing (package: gtk4)"
pkg-config --exists gtk4-layer-shell-0 || fail "layer shell library is missing (package: gtk4-layer-shell)"
if $hyprland && [[ ! -f $hyprland_config ]]; then
    fail "$hyprland_config not found; start Hyprland once to create it, or install without --hyprland"
fi

checksum() {
    sha256sum -- "$1" | cut -d' ' -f1
}

back_up() {
    local target=$1 name=$2 backup=$record/$2.backup
    [[ ! -e $backup ]] || backup=$backup.$(date +%Y%m%d%H%M%S)
    cp -p -- "$target" "$backup"
    echo "backed up $target to $backup"
}

place() {
    local source=$1 target=$2 name=$3 mode=$4
    mkdir -p -- "$(dirname -- "$target")"
    if [[ -e $target ]] && [[ $(checksum "$target") != "$(cat "$record/$name.sum" 2>/dev/null)" ]]; then
        back_up "$target" "$name"
    fi
    install -m "$mode" -- "$source" "$target.new"
    checksum "$target.new" >"$record/$name.sum"
    printf '%s\n' "$target" >"$record/$name.path"
    mv -f -- "$target.new" "$target"
    echo "installed $target"
}

(cd -- "$project" && cargo build --release --locked -p onerice)
target_directory=$(cd -- "$project" && cargo metadata --format-version 1 --no-deps --locked | sed 's/.*"target_directory":"\([^"]*\)".*/\1/')
[[ -x $target_directory/release/onerice ]] || fail "release binary was not produced"

mkdir -p -- "$record"
staging=$(mktemp -d)
trap 'rm -rf -- "$staging"' EXIT
for template in onerice.desktop onerice.lua; do
    sed "s|@BINARY@|$binary|g" "$project/packaging/$template" >"$staging/$template"
done

place "$target_directory/release/onerice" "$binary" binary 755
place "$staging/onerice.desktop" "$data_home/applications/onerice.desktop" desktop 644

if $hyprland; then
    place "$staging/onerice.lua" "$hyprland_module" module 644
    place "$project/packaging/onerice.rasi" "$config_home/rofi/onerice.rasi" rofi 644
    if ! grep -Fxq -- "$include" "$hyprland_config"; then
        back_up "$hyprland_config" hyprland
        cp -- "$hyprland_config" "$staging/hyprland.lua"
        printf '\n%s\n' "$include" >>"$staging/hyprland.lua"
        cat -- "$staging/hyprland.lua" >"$hyprland_config"
        checksum "$hyprland_config" >"$record/hyprland.sum"
        printf '%s\n' "$hyprland_config" >"$record/hyprland.path"
        printf '%s\n' "$include" >"$record/hyprland.include"
        echo "updated $hyprland_config"
    fi
fi

echo "done. run: $binary"
