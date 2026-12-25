# OneRice

Created by [@infectedwarelol](https://github.com/infectedwarelol).

![The OneRice home screen with pinned tiles and recent apps](screenshots/home.png)

OneRice is a console-style dashboard for Hyprland on Arch Linux. It turns the desktop into something you can use from the couch: big tiles, a sidebar, your games and apps in one place, a store, settings and a quick menu, all with a keyboard, a mouse or a controller. It borrows the feel of a living room console, but the design is its own, with dark gray surfaces, one green accent and stepped rice terraces. Everything is one Rust program.

| Getting around | Quick menu | Store |
| --- | --- | --- |
| ![Moving between tiles, the library and the quick menu](screenshots/navigation.gif) | ![Quick menu with volume, network and power](screenshots/quick-menu.png) | ![Store showing a package from the Arch repositories](screenshots/store.png) |

## Install

Clone the repo, then run the installer as your normal user. It never asks for sudo.

```bash
git clone https://github.com/infectedwarelol/OneRice.git ~/OneRice
~/OneRice/install.sh --hyprland
```

The installer:

- builds OneRice with `cargo build --release`
- installs it to `~/.local/bin/onerice` and adds it to your app menu
- with `--hyprland`, starts it with Hyprland and binds Super+Home, Super+O, Super+D and Alt+Tab, by adding one line to `~/.config/hypr/hyprland.lua`
- with `--hyprland`, also installs a matching rofi theme to `~/.config/rofi/onerice.rasi`
- backs up every file it replaces or edits

Leave out `--hyprland` if you only want the program and the app menu entry.

It does not install packages. You need these first:

```bash
sudo pacman -S --needed rust pkgconf gtk4 gtk4-layer-shell sqlite grim noto-fonts networkmanager pipewire wireplumber
```

You also need Hyprland with the new Lua config file. Start Hyprland once before installing so `hyprland.lua` exists. Built and tested on Hyprland 0.57.

Log out and back in when it finishes.

## Use

| Keyboard | Action |
| --- | --- |
| Super+Home, Super+O or Super+D | Show or hide OneRice |
| Hold Alt, press Tab | Show open windows and pick the next one, release Alt to switch |
| Alt+Shift+Tab, Alt+Left, Alt+Right | Move through the open windows while Alt is held |
| Alt+Esc | Close the window switcher without switching |
| Arrow keys, Tab | Move around |
| Enter | Open |
| Esc | Back |
| Menu or Shift+F10 | Options for the selected tile, game or app |
| Page Up / Page Down | Previous or next page |
| Ctrl+F or / | Search |
| F1 | Quick menu |

On a controller, the guide button opens the quick menu, even while a game is running. You can pick another button in Settings. Selecting a text field with a controller opens an on-screen keyboard.

You can also control it from a terminal, or bind these in Hyprland:

| Command | Does |
| --- | --- |
| `onerice` | Starts OneRice, or brings it back |
| `onerice toggle dashboard` | Shows or hides it |
| `onerice toggle quick-menu` | Also `search`, `notifications` and `power` |
| `onerice open store` | Also `home`, `library`, `settings` and `profile` |
| `onerice quit` | Closes it |

To make your rofi launcher match, use `rofi -show drun -theme ~/.config/rofi/onerice.rasi` as its command in `hyprland.lua`.

## What it does

![My Games & Apps with installed apps](screenshots/library.png)

- **Home.** Tiles you can pin, move, resize and remove, with the apps you opened last underneath.
- **My Games & Apps.** Finds installed apps and Flatpaks, plus games from Steam, Lutris and Heroic. New ones show up on their own.
- **Store.** Searches the Arch repositories, Flathub and the AUR together. AUR packages show their PKGBUILD before you can install them, and are never built as root.
- **Quick menu.** Volume, brightness, Wi-Fi, Bluetooth, sound output, do not disturb and power.
- **Search.** Games, apps, pages and settings, from anywhere.
- **Notifications.** Popups and a history with actions, when no other notification daemon is running.
- **Power menu.** Sleep, restart, shut down and log out. It asks before doing anything.
- **Settings.** Accent, background, reduced motion, display, audio, network and controller. A new display mode goes back by itself after 15 seconds unless you keep it.

![Appearance settings](screenshots/settings.png)

## Rust

| Crate | Does |
| --- | --- |
| `onerice` | The program itself, the commands above and the control socket |
| `onerice-ui` | Every page and panel, the theme, icons and wallpapers |
| `onerice-settings` | The settings page and Hyprland display modes |
| `onerice-system` | Game detection, network, Bluetooth, audio, store, notifications, power and controllers |
| `onerice-core` | Shared types, config and focus movement |

If you change anything under `crates/`, run the installer again:

```bash
~/OneRice/install.sh
```

## Make it yours

| What | Where |
| --- | --- |
| Accent, background, motion | Settings, Appearance |
| Resolution, refresh rate, scale | Settings, Display |
| Quick menu button on the controller | Settings, System |
| Name, status and picture | Profile |
| Everything above, as a file | `~/.config/onerice/config.toml` |
| Tiles, hidden apps and recents | `~/.local/state/onerice/state.toml` |
| Colors, sizes and timings | `crates/onerice-ui/src/theme.rs` |
| Super+Home, Super+O, Super+D, Alt+Tab | `packaging/onerice.lua`, then run the installer again |
| Rofi theme | `packaging/onerice.rasi`, then run the installer again |

The accent in `config.toml` can be any color, written as `accent = "#3f9b46"` under `[appearance]`.

## Performance

- It waits for events from Hyprland, NetworkManager, BlueZ and PipeWire instead of asking them over and over.
- Files, network and packages are handled away from the interface, so it never waits on them.
- It draws on the CPU by default, which used less memory and was smoother here than the graphics card.

Measured with the release build at 1920x1080 on an i5-6500 and an RTX 3050, in a nested Hyprland session:

| | CPU drawing (default) | Vulkan |
| --- | --- | --- |
| Memory on Home (RSS) | 122 MB | 293 MB |
| Typical time between frames | 5.6 ms | 20.5 ms |

After opening every page it sits at about 133 MB, with 0% CPU while idle. To try the graphics card instead, start it with `GSK_RENDERER=vulkan onerice`.

## Uninstall

```bash
~/OneRice/uninstall.sh
```

This removes OneRice and puts back the files the installer backed up. If you edited `hyprland.lua` since, it only takes out its own line. Your settings stay, unless you add `--purge`.

## If something looks off

- **The installer says `hyprland.lua` was not found.** Start Hyprland once so it creates the file. The older `hyprland.conf` is not supported.
- **The store says to update the system first.** Installing with updates pending can break Arch, so run `sudo pacman -Syu` and try again.
- **Notifications don't show up in OneRice.** Another daemon such as mako or dunst is already handling them.
- **Brightness is unavailable.** Only built-in screens with a backlight can be adjusted.
- **A Bluetooth keyboard won't pair.** Devices that need a pairing code are not supported yet. Pair them with `bluetoothctl`.

Real Bluetooth and Wi-Fi adapters, laptop backlights and physical controllers have not been tested yet, only simulated ones. If something is wrong with yours, please open an issue.

## Credits

Built on [Hyprland](https://hyprland.org), [GTK](https://gtk.org), [gtk4-rs](https://gtk-rs.org), [gtk4-layer-shell](https://github.com/wmww/gtk4-layer-shell), [zbus](https://github.com/dbus2/zbus) and [Tokio](https://tokio.rs). Text is set in [Noto Sans](https://fonts.google.com/noto).
