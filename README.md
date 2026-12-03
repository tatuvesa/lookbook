# Lookbook

A small GTK4 / libadwaita app (Rust) for switching icon and cursor themes, with a store to find new ones.

- **Icons**: every installed icon theme, with a preview of folders, file types, system icons and your own apps.
  Apps the theme has no icon for are dimmed, and the page shows how many of your apps it covers.
- **Cursors**: every installed cursor theme, with animated previews of 13 cursor states.
  Hover a preview to try the real cursor. Pick a size and apply.
- **Explore**: browse icon and cursor themes from the Pling store (gnome-look.org) and install them
  into `~/.local/share/icons` with one click.
- **Preferences** (the gear button, or Ctrl+,): light, dark or system style, custom corner rounding
  (square to extra round, for the window and for everything inside it), preview sizes, cursor
  animation, which page to open on, and which desktop to apply themes for.

| Icons | Cursors | Explore |
|---|---|---|
| ![Icons, dark](docs/screenshots/icons-dark.png) | ![Cursors, dark](docs/screenshots/cursors-dark.png) | ![Explore, dark](docs/screenshots/explore-dark.png) |
| ![Icons, light](docs/screenshots/icons-light.png) | ![Cursors, light](docs/screenshots/cursors-light.png) | ![Explore, light](docs/screenshots/explore-light.png) |

Themes you installed yourself (anything in `~/.local/share/icons` or `~/.icons`) can be removed from
the app; they are moved to the trash.

## Install

Lookbook is built from source on Arch Linux and Arch-based distros (EndeavourOS, CachyOS, Manjaro
and others). It installs as a normal pacman package, so it uninstalls like any other.

**1. Install git and the build tools** (most Arch installs already have them, but plain Arch and
Manjaro often don't have the build tools):

```bash
sudo pacman -Syu --needed git base-devel
```

This also brings your system up to date, which Arch expects before anything new is installed.

**2. Download, build and install Lookbook:**

```bash
git clone https://github.com/tatuvesa/lookbook.git ~/lookbook && cd ~/lookbook/arch && makepkg -si
```

This downloads Lookbook into a `lookbook` folder in your home folder, installs whatever else it needs
(including Rust, which is only needed for building), builds it, runs its tests, and then asks for your
password to install the package. Building takes a few minutes. Then open **Lookbook** from your app
launcher, or run `lookbook`.

- If pacman asks which provider to use for `cargo`, pick `rust` (the default), unless you already
  use rustup.
- To remove Rust again once Lookbook is built, use `makepkg -sir` instead of `makepkg -si`.
- **Cannot find the fakeroot binary**: step 1 was skipped. Run it, then the update command below.
- **destination path '…/lookbook' already exists**: it was downloaded before, maybe by an attempt
  that failed. Run the update command below instead.
- **Lookbook can't be built yet**: something is missing or too old. The lines under it say what,
  and give the command that fixes it. Run that, then the update command below.
- **Package 'ministream', required by 'libadwaita-1', not found**: your libadwaita is a build that
  carries its own copy of ministream (such as `libadwaita-without-adwaita-git` from the AUR). Run
  `sudo pacman -S --needed ministream`, then the update command below. Newer copies of Lookbook
  install it for you.
- **The file `libadwaita-1.pc` needs to be installed** (or another `.pc` file), from an older copy
  of Lookbook or from running `cargo` yourself: this message is misleading, and often appears when
  the library is installed but too old, or something it needs is missing. Run
  `~/lookbook/check-deps.sh` to see which, and how to fix it.

### Updating

```bash
cd ~/lookbook && git pull && cd arch && makepkg -sif
```

The `f` rebuilds even when the version number hasn't changed.

### Uninstalling

```bash
sudo pacman -R lookbook
```

Themes you installed from the Explore page stay in `~/.local/share/icons`; delete them from
Lookbook first if you want them gone too. You can also delete the downloaded folder with
`rm -rf ~/lookbook`.

### Dependencies

Step 1 installs the build tools; step 2 installs everything else, from the official Arch
repositories:

| Needed for | Packages |
|---|---|
| Running | `gtk4` (4.16 or newer), `libadwaita` (1.7 or newer), `glib2`, `pango`, `gsettings-desktop-schemas`, `adwaita-icon-theme`, `xz` |
| Building | `base-devel` (the C compiler, `pkg-config` and `fakeroot`), and `cargo`: Rust 1.92 or newer, from the `rust` package or rustup. The Rust libraries Lookbook uses are downloaded by cargo during the build, at the exact versions in `Cargo.lock`. |
| Optional | `gtk-update-icon-cache`, which makes themes installed from the store load faster |

The tools each desktop uses for changing themes (`plasma-apply-cursortheme`, `xfconf-query`,
`hyprctl` and so on) come with that desktop; Lookbook only uses the ones it finds.

### Installing just for your user

`./install.sh`, run from the cloned folder, builds Lookbook and installs it into `~/.local` without
sudo; `./install.sh uninstall` removes it. It needs Rust 1.92 or newer (`sudo pacman -S rust`), the
build tools from step 1 and the packages in the Running row above, and it doesn't install them: it
checks for them first and says what to install. Lookbook doesn't update with your system this way;
run `git pull` and `./install.sh` again.

### Other distros

Not tested, but `./install.sh` should work anywhere with Rust 1.92+, a C compiler, `pkg-config` and the
development packages for GTK 4.16+ and libadwaita 1.7+ (for example `gtk4-devel libadwaita-devel`
on Fedora, or `libgtk-4-dev libadwaita-1-dev` on Debian and Ubuntu). libadwaita 1.7 arrived with
GNOME 48, so older releases (Ubuntu 24.04 and Linux Mint 22, for example) can't build Lookbook.
`./check-deps.sh` says what is missing.

### If a theme doesn't apply

Run `lookbook --info`. It shows which desktop Lookbook detected and which icon and cursor themes are
active. Some desktops only show a new cursor after logging out and back in; Lookbook says so when it
applies one (see [Supported desktops](#supported-desktops)). If the wrong desktop was detected,
pick the right one under **Desktop** in Lookbook's preferences.

## Supported desktops

The desktop is detected at startup; you can see which one, or choose another, under **Desktop** in
the preferences. Applying a theme always
updates the shared places most apps read (gsettings, GTK 3/4 `settings.ini`, qt5ct/qt6ct when present,
and `~/.icons/default` for cursors), then whatever the desktop itself uses:

| Desktop | Icons | Cursors |
|---|---|---|
| DankMaterialShell | `dms ipc` (DMS then updates everything else) | DMS `settings.json`, which DMS watches |
| GNOME, Budgie, Pantheon | gsettings | gsettings |
| KDE Plasma | `plasma-changeicons` | `plasma-apply-cursortheme`, size in `kcminputrc` |
| Xfce | xfconf | xfconf |
| Cinnamon | `org.cinnamon.desktop.interface` | same |
| MATE | `org.mate.interface` | `org.mate.peripherals-mouse` |
| COSMIC | its `icon_theme` file | shared places (after re-login) |
| Hyprland | shared places | `hyprctl setcursor` |
| Sway | shared places | `swaymsg seat * xcursor_theme` |
| niri, others | shared places | shared places (after re-login) |

If a Hyprland, Sway or niri config file pins a different cursor theme (for example
`env = XCURSOR_THEME,…`), Lookbook applies the change and tells you which line will undo it at the
next login; it doesn't edit those files.

Plasma refuses cursor themes marked hidden (Adwaita is one) in its own tool; Lookbook then saves the
choice in Plasma's config, and it shows after logging out and back in.

While **Desktop** is set to Automatic, `LOOKBOOK_DESKTOP=kde` (or gnome, xfce, cinnamon, mate,
cosmic, hyprland, sway, niri, dms, other) also overrides the detection.

Preferences are saved in `~/.config/lookbook/settings.json`; the command line uses the desktop
chosen there too.

## Command line

```bash
lookbook --info                     # detected desktop and active themes
lookbook --list                     # installed themes
lookbook --set-icons Papirus-Dark
lookbook --set-cursor Bibata-Modern-Ice 32
```

`lookbook --info` is the first thing to check when something doesn't apply on a friend's setup.

## Tests

```bash
cargo test                          # unit tests, plus each desktop backend in a sandbox
tests/arch-container-test.sh        # fresh Arch in a rootless container: makepkg, then real
                                    # GNOME, Cinnamon, MATE, Xfce and Plasma tools (31 checks)
tests/arch-container-test.sh clean  # delete the container (several GB)
```

The container test needs no sudo or Docker, only util-linux `unshare` and a `/etc/subuid` entry
(Arch creates one for every user). It downloads the official Arch bootstrap image and checks its
signature against the Arch keyring.

### Screenshots

The images in `docs/screenshots` are taken by the app itself, so they all come out the same size.
This runs Lookbook on a headless display with default preferences, saves each page as
`icons-dark.png`, `cursors-dark.png` and `explore-dark.png` (2048 × 1536), and quits. Start the
display, open <http://localhost:8085> in a browser window at least 1024 × 768 (the display only
draws while something is watching it, and shrinks the window to fit), then run Lookbook:

```bash
gtk4-broadwayd :5 &
```

```bash
GDK_BACKEND=broadway BROADWAY_DISPLAY=:5 GDK_SCALE=2 ADW_DEBUG_COLOR_SCHEME=prefer-dark \
    LOOKBOOK_SCREENSHOTS=docs/screenshots LOOKBOOK_SCREENSHOT_ICONS=Hatter-Purple lookbook
```

`LOOKBOOK_SCREENSHOT_ICONS` and `LOOKBOOK_SCREENSHOT_CURSORS` pick the themes shown; the active ones
are used otherwise. Use `prefer-light` for the light versions.

## Files

| Path | Purpose |
|---|---|
| `src/desktop.rs` | Desktop detection, reading and applying themes per desktop |
| `src/themes.rs` | Finding installed themes, icon coverage of installed apps |
| `src/cursors.rs` | Reading XCursor files for previews |
| `src/store.rs` | Store API, downloads, safe extraction and install |
| `src/cli.rs` | Command-line options |
| `src/settings.rs` | Preferences, saved in `~/.config/lookbook/settings.json` |
| `src/ui/` | The window, the three pages and the preferences dialog |
| `arch/PKGBUILD` | Arch package (in its own folder, since makepkg uses `./src` as scratch space) |
| `check-deps.sh` | Checks the build tools and libraries before building; run by the PKGBUILD and `install.sh` |

Store installs are recorded in `~/.local/share/lookbook/installed.json`; preview images are cached in
`~/.cache/lookbook`.

## License

Lookbook is free software under the [GNU General Public License v3.0 or later](LICENSE): you can
use, share, change and fork it, as long as what you share stays under the same license.
